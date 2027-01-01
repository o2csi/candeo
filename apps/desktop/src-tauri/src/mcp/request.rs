//! What an assistant asks someone to agree to, while nobody has answered
//! (`docs/design/mcp-server.md` §3.2): one request at a time, shown in Candeo's
//! window.
//!
//! The call that asks holds a [`Place`] and waits on it. Whatever ends the call
//! drops the place, and the request with it. An answer does not act by itself:
//! the change is made by the closure that **takes** the request on the main
//! thread, so that a request withdrawn first is never carried out, however far
//! its answer got.

use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rmcp::model::{ProgressNotificationParam, ProgressToken};
use rmcp::service::RequestContext;
use rmcp::{Peer, RoleServer};
use serde_json::Value;
use tauri::{AppHandle, Manager};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::failure::Failure;
use crate::CmdResult;

/// Emitted when a request shows or ends; the window reads the one waiting.
pub const REQUEST_CHANGED: &str = "candeo://mcp-request";

/// How long an answer is waited for. It bounds the answer alone: a change agreed
/// to in time is made.
pub(crate) const PATIENCE: Duration = Duration::from_secs(120);

/// How often a call that waits says it is still there, to an assistant that gave
/// a progress token: some give up on a silent call.
const PROGRESS: Duration = Duration::from_secs(5);

/// What someone answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    Refused,
    /// `always`: assistants may do such a change unasked from now on.
    Agreed {
        always: bool,
    },
}

/// The one request there can be, in Candeo.
#[derive(Default)]
pub(crate) struct Asking {
    next: AtomicU64,
    current: Mutex<Option<Pending>>,
    /// Tells the window, once the application is there.
    changed: OnceLock<Box<dyn Fn() + Send + Sync>>,
}

struct Pending {
    id: u64,
    /// What the window shows; absent while it is being prepared.
    shown: Option<Value>,
    /// Where the answer goes, until there is one.
    answer: Option<oneshot::Sender<Answer>>,
}

impl Asking {
    pub(crate) fn on_change(&self, tell: impl Fn() + Send + Sync + 'static) {
        let _ = self.changed.set(Box::new(tell));
    }

    fn changed(&self) {
        if let Some(changed) = self.changed.get() {
            changed();
        }
    }

    /// Takes the place, before anything slow is prepared for it: two calls
    /// preparing at once would end in one of them refused after its work.
    pub(crate) fn reserve(self: &Arc<Self>) -> Result<Place, Failure> {
        let mut current = self.current.lock().unwrap();
        if current.is_some() {
            return Err(Failure::new("mcpConfirmationPending"));
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed) + 1;
        let (answer, answered) = oneshot::channel();
        *current = Some(Pending {
            id,
            shown: None,
            answer: Some(answer),
        });
        Ok(Place {
            asking: Arc::clone(self),
            id,
            answered,
        })
    }

    /// The request to show: one that waits for its answer.
    pub(crate) fn shown(&self) -> Option<Value> {
        let current = self.current.lock().unwrap();
        let pending = current.as_ref().filter(|p| p.answer.is_some())?;
        pending.shown.clone()
    }

    /// Someone's answer to the request `id`, from the window `window`. False when
    /// that request no longer waits: another one may, which this does not answer.
    pub(crate) fn answer(&self, window: &str, id: u64, answer: Answer) -> CmdResult<bool> {
        if window != crate::single_instance::MAIN_WINDOW {
            return Err(Failure::unexpected(
                "an assistant's request was answered from another window",
            ));
        }
        let taken = {
            let mut current = self.current.lock().unwrap();
            current
                .as_mut()
                .filter(|p| p.id == id && p.shown.is_some())
                .and_then(|p| p.answer.take())
                .is_some_and(|waiting| waiting.send(answer).is_ok())
        };
        if taken {
            self.changed();
        }
        Ok(taken)
    }

    /// Time is up for the request `id`: withdrawn, unless it has its answer,
    /// which is true then.
    fn expire(&self, id: u64) -> bool {
        let mut current = self.current.lock().unwrap();
        let mine = current.as_ref().filter(|p| p.id == id);
        if mine.is_some_and(|p| p.answer.is_none()) {
            return true;
        }
        if mine.is_some() {
            *current = None;
        }
        drop(current);
        self.changed();
        false
    }

    /// Ends the request `id`, whatever became of it. True if it was still there.
    fn end(&self, id: u64) -> bool {
        let ended = {
            let mut current = self.current.lock().unwrap();
            let is_it = current.as_ref().is_some_and(|p| p.id == id);
            is_it.then(|| current.take()).flatten()
        };
        // An answer already hid it.
        if ended
            .as_ref()
            .is_some_and(|p| p.answer.is_some() && p.shown.is_some())
        {
            self.changed();
        }
        ended.is_some()
    }
}

/// The request of a call: dropped, it is withdrawn.
pub(crate) struct Place {
    asking: Arc<Asking>,
    id: u64,
    answered: oneshot::Receiver<Answer>,
}

impl Drop for Place {
    fn drop(&mut self) {
        self.asking.end(self.id);
    }
}

impl Place {
    /// Shows the request: `view` says everything but its number.
    pub(crate) fn show(&self, mut view: Value) {
        view["id"] = self.id.into();
        if let Some(pending) = self.asking.current.lock().unwrap().as_mut() {
            pending.shown = Some(view);
        }
        self.asking.changed();
    }

    /// Waits for the answer: `Ok` for an agreement, true to stop asking from now on.
    /// `beating` goes on meanwhile, and never holds the rest back.
    pub(crate) async fn agreed(
        &mut self,
        cancelled: &CancellationToken,
        beating: impl Future<Output = ()>,
    ) -> Result<bool, Failure> {
        let beating = async {
            beating.await;
            std::future::pending::<()>().await;
        };
        let answer = tokio::select! {
            biased;
            answer = &mut self.answered => answer.ok(),
            () = cancelled.cancelled() => return Err(ended()),
            () = tokio::time::sleep(PATIENCE) => {
                // Closed first: an answer given by now counts, none can come.
                if !self.asking.expire(self.id) {
                    return Err(Failure::new("mcpNotConfirmed"));
                }
                self.answered.try_recv().ok()
            }
            () = beating => None,
        };
        match answer {
            Some(Answer::Agreed { always }) => Ok(always),
            Some(Answer::Refused) => Err(Failure::new("mcpDeclined")),
            None => Err(ended()),
        }
    }

    /// What the closure making the change carries, to take the request with.
    pub(crate) fn claim(&self, cancelled: &CancellationToken) -> Claim {
        Claim {
            asking: Arc::clone(&self.asking),
            id: self.id,
            cancelled: cancelled.clone(),
        }
    }
}

/// The right to make the change of one request, once.
pub(crate) struct Claim {
    asking: Arc<Asking>,
    id: u64,
    cancelled: CancellationToken,
}

impl Claim {
    /// Takes the request away: from here on, nothing stops the change. Refused
    /// when it was withdrawn first, or when its call or MCP ended, read last: an
    /// end that came while the request was being taken counts.
    pub(crate) fn take(self) -> Result<(), Failure> {
        if self.asking.end(self.id) && !self.cancelled.is_cancelled() {
            Ok(())
        } else {
            Err(ended())
        }
    }
}

/// A call that ended before it did anything. Nobody reads it: the log does.
pub(crate) fn ended() -> Failure {
    Failure::new("mcpCallEnded")
}

/// Says every few seconds that a call goes on, to an assistant that asked to
/// know.
pub(crate) struct Beat(Option<(Peer<RoleServer>, ProgressToken)>);

impl Beat {
    pub(crate) fn new(context: &RequestContext<RoleServer>) -> Self {
        let token = context.meta.get_progress_token();
        Self(token.map(|token| (context.peer.clone(), token)))
    }

    /// Goes on until dropped, or until nobody listens.
    pub(crate) async fn beating(&self) {
        let Some((peer, token)) = &self.0 else {
            return;
        };
        let start = tokio::time::Instant::now();
        let mut every = tokio::time::interval_at(start + PROGRESS, PROGRESS);
        for count in 1u32.. {
            every.tick().await;
            let progress = ProgressNotificationParam::new(token.clone(), f64::from(count));
            if peer.notify_progress(progress).await.is_err() {
                return;
            }
        }
    }
}

// ---------------------------------------------------------------- the window

fn asking(app: &AppHandle) -> Option<Arc<Asking>> {
    Some(Arc::clone(&app.try_state::<super::Mcp>()?.asking))
}

/// The request waiting for an answer, if any: read when the window opens, and
/// each time [`REQUEST_CHANGED`] is heard.
#[tauri::command]
pub fn mcp_request(app: AppHandle) -> Option<Value> {
    asking(&app)?.shown()
}

/// Someone's answer to a request, by its number.
#[tauri::command]
pub fn answer_mcp_request(
    app: AppHandle,
    window: tauri::WebviewWindow,
    id: u64,
    agreed: bool,
    always: bool,
) -> CmdResult<bool> {
    let answer = if agreed {
        Answer::Agreed { always }
    } else {
        Answer::Refused
    };
    match asking(&app) {
        Some(asking) => asking.answer(window.label(), id, answer),
        None => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const YES: Answer = Answer::Agreed { always: false };

    fn shown(asking: &Arc<Asking>) -> Place {
        let place = asking.reserve().unwrap();
        place.show(serde_json::json!({}));
        place
    }

    /// The answer and the end of the two minutes come together: the first of
    /// them holds, and the other finds it settled.
    #[test]
    fn an_answer_given_as_time_runs_out_counts() {
        let asking = Arc::<Asking>::default();
        let mut place = shown(&asking);
        assert!(asking.answer("main", place.id, YES).unwrap());
        assert!(asking.expire(place.id));
        assert_eq!(place.answered.try_recv(), Ok(YES));
        assert!(place.claim(&CancellationToken::new()).take().is_ok());

        let late = shown(&asking);
        assert!(!asking.expire(late.id));
        assert!(!asking.answer("main", late.id, YES).unwrap());
    }

    /// The window reads the request when it is told to: when it shows, and once
    /// when it ends, however it does. One that never showed ends in silence.
    #[test]
    fn the_window_is_told_when_a_request_shows_and_when_it_ends() {
        let asking = Arc::<Asking>::default();
        let told = Arc::new(Mutex::new(Vec::<bool>::new()));
        let (tell, reader) = (Arc::clone(&told), Arc::downgrade(&asking));
        asking.on_change(move || {
            let waiting = reader.upgrade().unwrap().shown().is_some();
            tell.lock().unwrap().push(waiting);
        });
        let heard = || std::mem::take(&mut *told.lock().unwrap());

        drop(asking.reserve().unwrap());
        assert!(heard().is_empty());

        drop(shown(&asking));
        assert_eq!(heard(), [true, false], "withdrawn");

        let answered = shown(&asking);
        assert!(asking.answer("main", answered.id, YES).unwrap());
        drop(answered);
        assert_eq!(heard(), [true, false], "answered");

        let late = shown(&asking);
        assert!(!asking.expire(late.id));
        drop(late);
        assert_eq!(heard(), [true, false], "late");
    }

    /// The call went while its change was queued, before anything said it was
    /// cancelled.
    #[test]
    fn a_change_whose_request_is_gone_is_not_made() {
        let asking = Arc::<Asking>::default();
        let place = shown(&asking);
        let claim = place.claim(&CancellationToken::new());
        assert!(asking.answer("main", place.id, YES).unwrap());
        drop(place);
        assert_eq!(claim.take().unwrap_err().code, "mcpCallEnded");
    }
}
