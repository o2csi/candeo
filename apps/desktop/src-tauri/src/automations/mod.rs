//! Automations: rules that interrupt the effect applied on a device for a while,
//! then give it back (#106, `docs/design/inputs-and-automations.md` §3).
//!
//! The effect someone applied, remembered in `activeEffects`, is a device's
//! resting state; a rule replaces it for the length of an occurrence and never
//! rewrites that record, so when the rule ends the device goes back to what
//! someone chose.
//!
//! A rule may instead draw a **layer** over what the device runs
//! (`docs/design/composition.md` §3.6). Nothing is replaced then, so nothing is
//! given back: the scheduler hands the engine the list of overlays wanted on
//! each device, and the engine draws them over whatever it draws. In the rules'
//! order, those above the first that interrupts are drawn, the first on top,
//! [`MAX_OVERLAYS`] at most; those under it are hidden.
//!
//! # Two halves
//!
//! - [`resolver`] decides, and is pure: which occurrences are under way on a
//!   device at an instant.
//! - The scheduler here applies: a thread that asks the resolver every second, on
//!   the second, and whenever something that changes the answer happens, then
//!   starts or ends interruptions through the engine.
//!
//! Rules live in Rust, not in the window: they must hold with the window closed.
//!
//! # Runs
//!
//! Occurrences of one rule that start before the previous one ended — every
//! second for a second, every minute for a minute — are **one run**: the effect
//! is not restarted at each, and Resume dismisses the run, not one second of it.
//!
//! # Locks
//!
//! [`Automations`] holds its tables for as long as it takes to read or change
//! them, and **never** across an engine call, an HID write or a disk access —
//! the rule [`AppState`] states for its own tables. The scheduler decides under
//! the lock and acts after releasing it.

pub mod resolver;
mod visits;
mod waits;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use candeo_device::Layout;
use chrono::{DateTime, TimeZone};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::activity::{self, Cause, Part};
use crate::runtime::composition::LayerStart;
use crate::runtime::overlays::{Overlay, MAX_OVERLAYS};
use crate::runtime::presses::{Listening, Press};
use crate::runtime::{Candidate, DeviceEngineStatus, Engine, EngineStatus};
use crate::signals::store::Held;
use crate::{AppState, CmdResult, DeviceRef, Failure};
use resolver::{Context, Occurrence, Rule, RuleLayer, Show, What};
use visits::Front;
use waits::{Look, Mark, Waits};

/// How late an occurrence may start after the last one ended and still continue
/// its run: one tick and a half. The scheduler wakes every second, and a tick
/// that runs late must not read two touching occurrences as separate.
const CHAIN_MS: i64 = 1500;

/// Milliseconds in a day: how long a dismissal is remembered after its run.
const DAY_MS: i64 = 86_400_000;

/// What the window and the tray show of an interruption.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct InterruptionStatus {
    /// The rule's id.
    pub rule: String,
    /// The rule's name, as someone wrote it; empty when they did not.
    pub name: String,
    /// The effect it shows.
    pub effect: String,
    /// When it ends, in epoch milliseconds; absent while occurrences keep
    /// following one another, since no one knows when that stops.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
}

/// What the window and the assistants show of a rule's layer on a device.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct OverlayStatus {
    /// The rule's id.
    pub rule: String,
    /// The rule's name, as someone wrote it; empty when they did not.
    pub name: String,
    /// The effect it draws.
    pub effect: String,
    /// When it ends, as [`InterruptionStatus::until`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
    /// In the frames the device's loop composes; false while it waits for an
    /// effect Candeo draws.
    pub drawn: bool,
}

/// The scheduler's state, managed by Tauri beside [`AppState`].
#[derive(Default)]
pub struct Automations {
    tables: Mutex<Tables>,
    /// Wakes the scheduler before its next second. `None` until it started.
    wake: Mutex<Option<Sender<()>>>,
    /// Key presses, read while a layer they may end is shown. Only the scheduler
    /// changes it, and never under the tables' lock: the capture may be waiting
    /// for it to tell of a last press.
    keys: Mutex<Option<Listening>>,
}

#[derive(Default)]
struct Tables {
    /// Runs someone ended — Resume, or an effect applied by hand — as the end of
    /// the run, per device and rule: every run under way on the device then, not
    /// only the one on screen. An occurrence continuing the run stays dismissed
    /// and pushes that end further; one after a gap starts over. A try has its
    /// own: see [`Run`].
    dismissed: HashMap<Run, i64>,
    /// Rules tried by hand, and when.
    tried: HashMap<String, i64>,
    /// When the computer was last used, as [`Tables::unused_for`] holds it.
    last_input: Option<i64>,
    /// What the scheduler put on each device.
    running: HashMap<DeviceRef, Running>,
    /// The overlays of each device, the first on top. The engine's table says
    /// which are still wanted: *Resume*, a deletion or the closing of a device
    /// empties it without coming here.
    listed: HashMap<DeviceRef, Vec<Listed>>,
    /// Occurrences that did not start — an effect deleted since the rule was
    /// written, a device gone mid-write — or whose layer stopped on its own, so
    /// that one is reported once, not once a second until it ends.
    failed: HashMap<(DeviceRef, String, i64), Failed>,
    /// The occurrence of each layer waiting for its effect to be readable, or
    /// compiled, as the log last said it: not again at every tick.
    unread: HashMap<(DeviceRef, String), Occurrence>,
    /// What the window was last told of the rules.
    told: Told,
    /// The layers drawn, as the list of changes last said it, by device and rule.
    noted: BTreeMap<(DeviceRef, String), Noted>,
    /// The rules that last until a press.
    waits: Waits,
    /// What is in front, while a rule waits for an application.
    front: Front,
    /// Since when key presses are read for them.
    reading: Option<Instant>,
}

/// A rule's layer in the list of changes: what says it again once it goes, its
/// rule deleted meanwhile.
#[derive(Clone, Debug, PartialEq)]
struct Noted {
    effect: String,
    cause: Cause,
}

/// A layer's change to add to the list.
type Drawn = (DeviceRef, activity::Change, Cause);

/// What the window shows of the rules, per device.
#[derive(Default, PartialEq)]
struct Told {
    interruptions: HashMap<DeviceRef, InterruptionStatus>,
    overlays: HashMap<DeviceRef, Vec<OverlayStatus>>,
}

/// What a gesture dismisses: a rule's run on a device, or a try of it, which
/// ends apart from the run it was made during. A rule that waits for an
/// application has a run for each visit.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Run {
    device: DeviceRef,
    rule: String,
    tried: bool,
    visit: Option<u64>,
}

impl Run {
    fn of(device: DeviceRef, occurrence: &Occurrence) -> Self {
        Self {
            device,
            rule: occurrence.rule.clone(),
            tried: occurrence.tried,
            visit: occurrence.visit,
        }
    }

    /// Whether an occurrence starting at `since` is of this run, dismissed until
    /// `until`: all of a visit is, whatever the time.
    fn goes_on(&self, since: i64, until: i64) -> bool {
        self.visit.is_some() || touches(since, until)
    }
}

struct Failed {
    /// What failed: something else, once the rule is corrected, is worth
    /// another try.
    what: What,
    /// When its occurrence was last under way, in epoch milliseconds.
    seen: i64,
}

/// An overlay as the scheduler listed it.
#[derive(Clone)]
struct Listed {
    occurrence: Occurrence,
    name: String,
    /// As [`Running::continued`].
    continued: bool,
    overlay: Arc<Overlay>,
}

struct Running {
    interruption: Occurrence,
    name: String,
    resting: Resting,
    /// A later occurrence continued this run: its end is no longer known.
    continued: bool,
    /// The rule, as the list of changes names it.
    cause: Cause,
}

/// What a device goes back to once no rule interrupts it.
///
/// Read at the **first** interruption and carried over when one rule hands the
/// device to another: by then the device shows the first rule's effect, which
/// is nobody's resting state.
#[derive(Clone, Debug, PartialEq)]
enum Resting {
    /// A host loop was running: the applied effect, restarted from
    /// `activeEffects` with its saved settings. Its `time` starts again from
    /// zero (§3.4): keeping the interrupted loop alive underneath would be two
    /// loops on one device.
    Applied,
    /// No host loop was running, so the firmware drove the lighting: its effect,
    /// read back before interrupting, since nothing else remembers it. `None`
    /// when it could not be read, and the device then goes dark rather than
    /// staying frozen on the rule's last frame.
    Firmware(Option<String>),
}

/// What a tick asks of a device.
#[derive(Debug, PartialEq)]
enum Change {
    /// Show this — the first interruption, or a switch to another rule.
    Interrupt(Box<Occurrence>),
    /// No rule applies any more: back to the resting state.
    GiveBack,
}

/// What the rules under way ask of a device, whatever runs there.
#[derive(Debug, Default, PartialEq)]
struct Answer {
    interruption: Option<Occurrence>,
    /// The first on top.
    overlays: Vec<Occurrence>,
}

/// What a tick reads, once for every device: idleness is the session's, not a
/// keyboard's, and so are the signals.
struct Moment<'a, Tz: TimeZone> {
    now: DateTime<Tz>,
    rules: &'a [Rule],
    paused: bool,
    idle: Option<i64>,
    signals: &'a BTreeMap<String, Held>,
    /// Whether key presses can be read on this system.
    keys: bool,
    /// Reads the program in front, and says when on a clock nobody sets; asked
    /// only when a rule waits for one.
    front: &'a dyn Fn() -> (Option<String>, Instant),
}

impl<Tz: TimeZone> Moment<'_, Tz> {
    /// Whether a rule that can run waits for an application.
    fn waits_for_an_application(&self) -> bool {
        let waits = |r: &Rule| {
            matches!(r.when, resolver::Trigger::App { .. })
                && r.switched_on()
                && r.problem().is_none()
        };
        !self.paused && self.rules.iter().any(waits)
    }
}

/// What came of a tick.
#[derive(Debug, Default, PartialEq)]
struct Ticked {
    /// What the window shows of the rules changed.
    changed: bool,
    /// The next tick is due at once: something ended overlays while this one
    /// was deciding, and it stopped there, or a rule's effect cannot run, and
    /// the rules under it are asked again.
    late: bool,
}

/// Why an occurrence is not listed.
enum Absent {
    /// It cannot start: the one after it has its place from the next tick.
    Failed,
    /// Its effect cannot be read now. It takes no place: the others do not wait
    /// for the disk with it.
    Unread,
}

/// Where a tick looks and acts besides the engine: the application's side,
/// which the tests stand in for.
struct Hands<'a> {
    layout: &'a dyn Fn(DeviceRef) -> Option<&'static Layout>,
    /// Reads a rule's layer from the library, ready to start on a device.
    prepare: &'a mut dyn FnMut(&str, &RuleLayer, &'static Layout) -> CmdResult<LayerStart>,
    /// Loads what a rule shows on a device, before anything there stops for it.
    ready: &'a mut dyn FnMut(DeviceRef, &Show) -> CmdResult<Ready>,
    /// Makes the change, with what [`Self::ready`] loaded for it.
    act: &'a mut dyn FnMut(DeviceRef, Change, Option<Ready>),
    /// Adds a rule's layer that came, changed or went to the list of changes,
    /// in the order it did beside what [`Self::act`] adds.
    tell: &'a mut dyn FnMut(Drawn),
}

/// Starts the scheduler: a thread of its own, for as long as the process runs,
/// like the hotplug watch.
pub(crate) fn start(app: &AppHandle) {
    let (sender, receiver) = mpsc::channel();
    let Some(automations) = app.try_state::<Automations>() else {
        tracing::error!("automations not managed, no rule will apply");
        return;
    };
    if let Some(state) = app.try_state::<AppState>() {
        state.engine.overlays().tell(sender.clone());
    }
    *automations.wake.lock().unwrap() = Some(sender);

    let app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("candeo-automations".into())
        .spawn(move || run(&app, &receiver));
    if let Err(e) = spawned {
        tracing::error!("automations not started, no rule will apply: {e}");
    }
}

/// Asks the scheduler to decide now rather than at the next second: a rule
/// edited, the pause toggled, a rule tried.
pub(crate) fn wake(app: &AppHandle) {
    if let Some(automations) = app.try_state::<Automations>() {
        if let Some(sender) = automations.wake.lock().unwrap().as_ref() {
            let _ = sender.send(());
        }
    }
}

fn run(app: &AppHandle, wake: &Receiver<()>) {
    tracing::info!("automations started");
    loop {
        tick(app);
        let now = chrono::Local::now().timestamp_millis();
        let look = app
            .try_state::<Automations>()
            .and_then(|a| a.tables.lock().unwrap().front.due());
        match wake.recv_timeout(until_next_look(now, look, Instant::now())) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// The wait until just past the next second, so that a tick reads the second it
/// is about — the hour, not 59 minutes 59 and a bit.
fn until_next_second(epoch_ms: i64) -> Duration {
    let into = epoch_ms.rem_euclid(1000) as u64;
    Duration::from_millis(1000 - into + 5)
}

/// The wait until the next second, or until `look` when it comes sooner: an
/// application coming in front settles then. One that is past was missed, the
/// settings unreadable or the decision long: it waits for the next second.
fn until_next_look(epoch_ms: i64, look: Option<Instant>, at: Instant) -> Duration {
    let second = until_next_second(epoch_ms);
    look.and_then(|look| look.checked_duration_since(at))
        .filter(|wait| !wait.is_zero())
        .map_or(second, |wait| wait.min(second))
}

/// One decision: what each open device should show, then acting on it.
fn tick(app: &AppHandle) {
    let (Some(automations), Some(state)) =
        (app.try_state::<Automations>(), app.try_state::<AppState>())
    else {
        return;
    };
    // Before anything is read: see [`crate::runtime::overlays`].
    let epoch = state.engine.overlays().epoch();
    let (rules, paused) = match read_rules(app) {
        Ok(read) => read,
        Err(e) => {
            tracing::debug!("automations skip a second, settings not read: {e}");
            automations.leave_keys(&state.engine);
            return;
        }
    };
    let signals = crate::signals::held(app);
    let moment = Moment {
        now: chrono::Local::now(),
        rules: &rules,
        paused,
        idle: crate::idle::idle_ms(),
        signals: &signals,
        keys: crate::runtime::presses::keys_available(),
        // Dated once read: what comes before it can wait for a device, and that
        // wait is no time in front.
        front: &|| (crate::front::front(), Instant::now()),
    };
    let mut hands = Hands {
        layout: &|device| crate::find_layout(device).ok(),
        prepare: &mut |rule, layer, layout| {
            crate::layers::rule_layer_start(app, rule, layer, layout)
        },
        ready: &mut |device, show| ready(app, device, show),
        act: &mut |device, change, ready| match change {
            Change::Interrupt(occurrence) => {
                if let Some(ready) = ready {
                    interrupt(app, device, *occurrence, ready, &rules);
                }
            }
            Change::GiveBack => give_back(app, device, None),
        },
        tell: &mut |(device, change, cause)| activity::record(app, device, None, change, cause),
    };
    let ticked = automations.tick(
        &state.engine,
        epoch,
        &moment,
        &state.open_devices(),
        &mut hands,
    );
    automations.follow_keys(&state.engine, || {
        let app = app.clone();
        state
            .engine
            .presses()
            .listen(move |press| pressed(&app, press))
    });
    if ticked.late {
        wake(app);
    }
    if ticked.changed {
        crate::tray::refresh(app);
        crate::tray::notify_state_changed(app);
    }
}

/// A key went down while a rule waits for one. On the capture's thread: nothing
/// is read from the disk, and the scheduler wakes only if a layer ended.
fn pressed(app: &AppHandle, press: Press) {
    // First: what is received from here on came after the press.
    let mark = Mark::now(chrono::Local::now().timestamp_millis());
    let (Some(automations), Some(state)) =
        (app.try_state::<Automations>(), app.try_state::<AppState>())
    else {
        return;
    };
    if automations.pressed(&state.engine, press, mark) {
        wake(app);
    }
}

impl Automations {
    /// Reads key presses while a layer they may end is shown, and no longer.
    fn follow_keys(&self, engine: &Engine, listen: impl FnOnce() -> Listening) {
        self.leave_keys(engine);
        let mut keys = self.keys.lock().unwrap();
        if keys.is_none() && self.waits_for_a_key(engine) {
            *keys = Some(listen());
            self.tables.lock().unwrap().reading = Some(Instant::now());
        }
    }

    /// Stops reading them once no such layer is shown, which needs no settings.
    fn leave_keys(&self, engine: &Engine) {
        let mut keys = self.keys.lock().unwrap();
        if keys.is_some() && !self.waits_for_a_key(engine) {
            self.tables.lock().unwrap().reading = None;
            *keys = None;
        }
    }

    fn waits_for_a_key(&self, engine: &Engine) -> bool {
        let tables = self.tables.lock().unwrap();
        engine.overlays().waits_for_a_key(tables.waits.armed())
    }

    /// Ends the layers waiting for `press`, with all that came up to `mark`;
    /// whether there was one.
    fn pressed(&self, engine: &Engine, press: Press, mark: Mark) -> bool {
        let Some((vid, pid)) = press.device else {
            return false;
        };
        let mut tables = self.tables.lock().unwrap();
        let Some(reading) = tables.reading else {
            return false;
        };
        let device = DeviceRef { vid, pid };
        let table = engine.overlays();
        let mut ended = table.pressed(device, press.scancode, press.at, reading);
        ended.retain(|rule| tables.waits.armed().contains(rule));
        for rule in &ended {
            tables.waits.end(rule, mark);
            if tables
                .tried
                .get(rule)
                .is_some_and(|&at| mark.covers_try(at))
            {
                tables.tried.remove(rule);
            }
        }
        if !ended.is_empty() {
            table.end(&ended);
        }
        !ended.is_empty()
    }

    /// What [`tick`] does, given what it read.
    fn tick<Tz: TimeZone>(
        &self,
        engine: &Engine,
        epoch: u64,
        moment: &Moment<Tz>,
        open: &HashSet<DeviceRef>,
        hands: &mut Hands,
    ) -> Ticked {
        let now = moment.now.timestamp_millis();
        let mut ticked = Ticked::default();
        // Before planning: a layer shown for the last second only is in no list
        // after it.
        let came = self.tables.lock().unwrap().came(engine, moment.rules);
        came.into_iter().for_each(&mut *hands.tell);
        let front = moment.waits_for_an_application().then(moment.front);
        let plan = self
            .tables
            .lock()
            .unwrap()
            .plan(moment, front, open, hands.layout);
        for (device, change, overlays) in plan {
            let Some(layout) = (hands.layout)(device) else {
                continue;
            };
            let mut ready = None;
            if let Some(Change::Interrupt(occurrence)) = &change {
                match occurrence.show().map(|show| (hands.ready)(device, show)) {
                    Some(Err(e)) => {
                        tracing::warn!(
                            device = %device,
                            rule = %occurrence.rule,
                            effect = %occurrence.effect(),
                            "a rule could not interrupt the device: {e}"
                        );
                        self.tables.lock().unwrap().fail(device, occurrence, now);
                        ticked.late = true;
                        continue;
                    }
                    loaded => ready = loaded.and_then(Result::ok),
                }
            }
            let current = self.tables.lock().unwrap().current(engine, device);
            let mut listed: Vec<Listed> = Vec::new();
            let mut places = 0;
            for occurrence in overlays {
                if places == MAX_OVERLAYS {
                    break;
                }
                let one = self.list(
                    &current,
                    device,
                    layout,
                    occurrence,
                    moment.rules,
                    now,
                    hands,
                );
                if !matches!(one, Err(Absent::Unread)) {
                    places += 1;
                }
                listed.extend(one);
            }
            if let Some(change) = change {
                // Those that go do so before the device changes hands, those
                // that come do so after: no frame shows one over an effect it
                // is not to be drawn on.
                let staying = listed
                    .iter()
                    .map(|l| Arc::clone(&l.overlay))
                    .filter(|o| current.iter().any(|c| c.is(o)))
                    .collect();
                if !engine.overlays().set(epoch, device, staying) {
                    ticked.late = true;
                    break;
                }
                (hands.act)(device, change, ready.take());
                ticked.changed = true;
            }
            let wanted = listed.iter().map(|l| Arc::clone(&l.overlay)).collect();
            if !engine.overlays().set(epoch, device, wanted) {
                ticked.late = true;
                break;
            }
            self.tables.lock().unwrap().listed.insert(device, listed);
        }
        let mut tables = self.tables.lock().unwrap();
        ticked.changed |= tables.tell(engine);
        let went = tables.went(engine, open, moment);
        drop(tables);
        went.into_iter().for_each(&mut *hands.tell);
        ticked
    }

    /// `occurrence` as the device's list holds it: the overlay there already
    /// when its rule's layer did not change and its run goes on, a new one
    /// otherwise. Why there is none is in the log.
    #[allow(clippy::too_many_arguments)]
    fn list(
        &self,
        current: &[Listed],
        device: DeviceRef,
        layout: &'static Layout,
        occurrence: Occurrence,
        rules: &[Rule],
        now: i64,
        hands: &mut Hands,
    ) -> Result<Listed, Absent> {
        let name = name_of(rules, &occurrence.rule);
        let same = current
            .iter()
            .find(|l| l.occurrence.rule == occurrence.rule && l.occurrence.what == occurrence.what)
            .filter(|l| continues(&occurrence, &l.occurrence));
        let continued =
            same.is_some_and(|same| goes_on(&same.occurrence, same.continued, &occurrence));
        if let Some(same) = same {
            if !same.failed() {
                return Ok(Listed {
                    overlay: Arc::clone(&same.overlay),
                    continued,
                    occurrence,
                    name,
                });
            }
            if same.occurrence.since == occurrence.since {
                // Stopped since this tick planned.
                self.tables.lock().unwrap().fail(device, &occurrence, now);
                return Err(Absent::Failed);
            }
        }

        let layer = occurrence.layer().ok_or(Absent::Failed)?;
        // Outside the tables' lock: this reads the library.
        let made = (hands.prepare)(&occurrence.rule, layer, layout)
            .and_then(|start| Overlay::new(layout, start).map_err(crate::layers::refusal_failure));
        let mut tables = self.tables.lock().unwrap();
        let waiting = (device, occurrence.rule.clone());
        match made {
            Ok(overlay) => {
                tables.unread.remove(&waiting);
                Ok(Listed {
                    occurrence,
                    name,
                    continued,
                    overlay,
                })
            }
            // The disk said no, not the effect, or the window is about to compile
            // it: the next second asks again.
            Err(e) if ["unexpected", "effectNotCompiled"].contains(&e.code) => {
                let before = tables.unread.insert(waiting, occurrence.clone());
                if before.is_none_or(|b| b.since != occurrence.since || b.what != occurrence.what) {
                    tracing::warn!(
                        device = %device,
                        rule = %occurrence.rule,
                        effect = %layer.effect,
                        "a rule's layer waits for its effect: {e}"
                    );
                }
                Err(Absent::Unread)
            }
            Err(e) => {
                tracing::warn!(
                    device = %device,
                    rule = %occurrence.rule,
                    effect = %layer.effect,
                    "a rule's layer cannot be drawn on the device: {e}"
                );
                tables.unread.remove(&waiting);
                tables.fail(device, &occurrence, now);
                Err(Absent::Failed)
            }
        }
    }

    /// *Resume*: ends every run under way on `device`, overlays included, and
    /// returns the effects of the layers that were drawn.
    fn end_all(
        &self,
        engine: &Engine,
        device: DeviceRef,
        under_way: impl FnOnce(&Tables) -> Vec<Occurrence>,
        mark: Mark,
    ) -> Vec<String> {
        let drawn = {
            let mut tables = self.tables.lock().unwrap();
            // Under the lock that ends them: a decision between the two could
            // settle another application.
            let under_way = under_way(&tables);
            tables.waits.resume(device, mark);
            // Those listed too: `under_way` is empty when the rules could not
            // be read.
            let listed = tables.current(engine, device);
            tables.listed.remove(&device);
            let drawn = listed.into_iter().map(|l| l.occurrence);
            let under_way = under_way.into_iter().chain(drawn);
            dismiss_runs(&mut tables, device, under_way);
            tables.forget_noted(device)
        };
        // After the dismissals: a list made without them is refused from here.
        engine.overlays().clear(device);
        drawn
    }
}

/// The name of the rule `id`, empty when nobody gave it one.
fn name_of(rules: &[Rule], id: &str) -> String {
    rules
        .iter()
        .find(|r| r.id == id)
        .map(|r| r.name.clone())
        .unwrap_or_default()
}

/// The rule `id` as the cause of a change, `effect` naming it when nobody did.
/// Tried by hand, it waited for no signal.
fn cause_of(rules: &[Rule], id: &str, effect: &str, tried: bool) -> Cause {
    let signal = rules
        .iter()
        .find(|r| r.id == id && !tried)
        .and_then(|r| match &r.when {
            resolver::Trigger::Signal { name, .. } => Some(name.clone()),
            _ => None,
        });
    Cause::Rule {
        part: if tried { Part::Tried } else { Part::Runs },
        rule: id.to_owned(),
        name: name_of(rules, id),
        effect: effect.to_owned(),
        signal,
    }
}

/// The rules that can run, and whether automations are paused.
fn read_rules(app: &AppHandle) -> CmdResult<(Vec<Rule>, bool)> {
    let settings = crate::storage::store(app)?.read_settings()?;
    let rules = settings
        .rules()
        .into_iter()
        .filter_map(Result::ok)
        .collect();
    Ok((rules, settings.preferences.automations_paused))
}

/// Whether `after` continues the run of `before`: it touches its end. Of two
/// visits to an application, only the same one does, whatever became of the
/// computer's clock: the next may come before the first is off the keys.
fn continues(after: &Occurrence, before: &Occurrence) -> bool {
    match (after.visit, before.visit) {
        (Some(after), Some(before)) => after == before,
        _ => touches(after.since, before.until),
    }
}

/// Whether an occurrence starting at `since` touches one that ended at `until`.
fn touches(since: i64, until: i64) -> bool {
    since <= until + CHAIN_MS
}

/// Whether the end of a run is unknown once `after` comes after `before`, whose
/// own was if `continued`. A try is no part of the rule's run, nor of another
/// try: it has its end. So has what follows an occurrence with none, its rule
/// turned from *while a signal holds* to a time, and the same occurrence with
/// another end, its rule changed meanwhile.
fn goes_on(before: &Occurrence, continued: bool, after: &Occurrence) -> bool {
    let timed = |o: &Occurrence| !o.tried && !o.open;
    timed(before)
        && timed(after)
        && (after.since > before.since || (continued && after.until == before.until))
}

/// What the occurrences under way ask of a device: the first with a `show`
/// interrupts it, and the layers listed before that one are drawn over it, or
/// all of them when none interrupts. Each rule counts once, at its first place;
/// a layer lighting nothing there, which `lights` tells, takes none.
///
/// A dismissed run follows its rule while occurrences keep touching: each pushes
/// the dismissal's end further, so Resume on "every second for a second" holds.
/// After a gap the rule comes back — the hour, the next hour. A try is no part
/// of that run: a new one is shown.
fn choose(
    under_way: Vec<Occurrence>,
    device: DeviceRef,
    dismissed: &mut HashMap<Run, i64>,
    lights: impl Fn(&RuleLayer) -> bool,
) -> Answer {
    let mut answer = Answer::default();
    let mut counted = HashSet::new();
    for occurrence in under_way {
        let key = Run::of(device, &occurrence);
        // One that waits for a press has its own mark of what *Resume* ended: its
        // next occurrence is another one, however soon.
        if let Some(until) = dismissed.get_mut(&key).filter(|_| !occurrence.waits) {
            if key.goes_on(occurrence.since, *until) {
                *until = (*until).max(occurrence.until);
                continue;
            }
            dismissed.remove(&key);
        }
        // Under what interrupts, nothing is chosen, but the loop goes on: a
        // dismissed run hidden there must not come back once it is not.
        if answer.interruption.is_some() || !counted.insert(occurrence.rule.clone()) {
            continue;
        }
        match &occurrence.what {
            What::Show(_) => answer.interruption = Some(occurrence),
            What::Layer(layer) => {
                if lights(layer) {
                    answer.overlays.push(occurrence);
                }
            }
        }
    }
    answer
}

/// What changes on a device, given what runs there and what should.
///
/// An occurrence of the running rule that continues its run, and shows the same,
/// changes nothing but the run's end: that is what keeps "every second for a
/// second" from restarting its effect every second. A rule changed meanwhile
/// takes the device again, as it is now (#465).
fn decide(current: Option<&mut Running>, answer: Option<Occurrence>) -> Option<Change> {
    match (current, answer) {
        (None, None) => None,
        (Some(running), Some(answer))
            if running.interruption.rule == answer.rule
                && running.interruption.what == answer.what
                && continues(&answer, &running.interruption) =>
        {
            running.continued = goes_on(&running.interruption, running.continued, &answer);
            running.interruption = answer;
            None
        }
        (_, Some(answer)) => Some(Change::Interrupt(Box::new(answer))),
        (Some(_), None) => Some(Change::GiveBack),
    }
}

impl Tables {
    /// What each open device needs: a change of what interrupts it, and the
    /// overlays it should have.
    ///
    /// `front` is what was read in front, or that nothing was, no rule asking.
    fn plan<Tz: TimeZone>(
        &mut self,
        moment: &Moment<Tz>,
        front: Option<(Option<String>, Instant)>,
        open: &HashSet<DeviceRef>,
        layout: &dyn Fn(DeviceRef) -> Option<&'static Layout>,
    ) -> Vec<(DeviceRef, Option<Change>, Vec<Occurrence>)> {
        let now = moment.now.timestamp_millis();
        let idle = moment.idle.map(|idle| self.unused_for(idle, now));
        match front {
            Some((read, at)) => self.front.look(read.as_deref(), at, now),
            None => self.front.forget(),
        }
        self.note_stopped(now);
        self.forget_old(moment.rules, now);
        let look = Look {
            now: &moment.now,
            rules: moment.rules,
            paused: moment.paused,
            signals: moment.signals,
            keys: moment.keys,
            tried: &self.tried,
        };
        self.waits.follow(&look, layout);
        // A device that closed keeps nothing. Reopened, it resumes its applied
        // effect, and the next tick interrupts it again if a rule still applies.
        self.running.retain(|device, _| open.contains(device));
        self.listed.retain(|device, _| open.contains(device));
        self.unread.retain(|(device, _), _| open.contains(device));

        open.iter()
            .map(|&device| {
                let under_way = resolver::active(
                    &Context {
                        now: moment.now.clone(),
                        rules: moment.rules,
                        paused: moment.paused,
                        tried: &self.tried,
                        idle,
                        signals: moment.signals,
                        waits: &self.waits,
                        front: self.front.settled(),
                    },
                    device,
                )
                .into_iter()
                .filter(|o| !self.has_failed(device, o, now))
                .collect();
                let answer = choose(under_way, device, &mut self.dismissed, |layer| {
                    layout(device).is_some_and(|l| layer.mask().resolve(l, None).is_ok())
                });
                let running = self.running.get_mut(&device);
                let change = decide(running, answer.interruption);
                if let (None, Some(running)) = (&change, self.running.get_mut(&device)) {
                    running.name = name_of(moment.rules, &running.interruption.rule);
                }
                (device, change, answer.overlays)
            })
            .collect()
    }

    /// `idle`, counted from the last input as it was first seen. The system
    /// counts by steps of about 16 ms on another clock than ours: the instant it
    /// gives moves by as much at each look, and an idle rule's occurrence, named
    /// by its start, would be another one each second.
    fn unused_for(&mut self, idle: i64, now: i64) -> i64 {
        let seen = now - idle;
        let kept = self.last_input.filter(|kept| (seen - kept).abs() < 1000);
        now - *self.last_input.insert(kept.unwrap_or(seen))
    }

    /// The overlays listed on `device` that the engine still wants there.
    fn current(&self, engine: &Engine, device: DeviceRef) -> Vec<Listed> {
        let wanted = engine.overlays().of(device);
        let listed = self.listed.get(&device).into_iter().flatten();
        listed
            .filter(|l| wanted.iter().any(|o| l.is(o)))
            .cloned()
            .collect()
    }

    /// Notes the occurrences whose layer stopped since the last tick: the one
    /// each overlay stood for then.
    fn note_stopped(&mut self, now: i64) {
        let stopped: Vec<(DeviceRef, Occurrence)> = self
            .listed
            .iter()
            .flat_map(|(device, listed)| listed.iter().map(|l| (*device, l)))
            .filter(|(_, l)| l.failed())
            .map(|(device, l)| (device, l.occurrence.clone()))
            .collect();
        for (device, occurrence) in stopped {
            self.fail(device, &occurrence, now);
        }
    }

    fn fail(&mut self, device: DeviceRef, occurrence: &Occurrence, now: i64) {
        self.failed.insert(
            (device, occurrence.rule.clone(), occurrence.since),
            Failed {
                what: occurrence.what.clone(),
                seen: now,
            },
        );
    }

    fn has_failed(&mut self, device: DeviceRef, occurrence: &Occurrence, now: i64) -> bool {
        let key = (device, occurrence.rule.clone(), occurrence.since);
        match self.failed.get_mut(&key) {
            Some(failed) if failed.what == occurrence.what => {
                failed.seen = now;
                true
            }
            // The rule changed: back to what failed, it is tried again too.
            Some(_) => {
                self.failed.remove(&key);
                false
            }
            None => false,
        }
    }

    /// The overlays of each device that has some, as they are shown.
    fn overlays(&self, engine: &Engine) -> HashMap<DeviceRef, Vec<OverlayStatus>> {
        self.listed
            .keys()
            .map(|&device| {
                let listed = self.current(engine, device);
                // One that stopped is out of the list from the next tick on.
                let running = listed.iter().filter(|l| !l.failed());
                (device, running.map(Listed::status).collect::<Vec<_>>())
            })
            .filter(|(_, overlays)| !overlays.is_empty())
            .collect()
    }

    /// Whether what is shown of the rules changed since it was last asked.
    fn tell(&mut self, engine: &Engine) -> bool {
        let running = self.running.iter();
        let told = Told {
            interruptions: running.map(|(d, r)| (*d, r.status())).collect(),
            overlays: self.overlays(engine),
        };
        let changed = told != self.told;
        self.told = told;
        changed
    }

    /// The rules' layers drawn since this was last asked, or showing another
    /// effect.
    fn came(&mut self, engine: &Engine, rules: &[Rule]) -> Vec<Drawn> {
        let mut came = Vec::new();
        for (device, overlays) in self.overlays(engine) {
            for overlay in overlays.into_iter().filter(|o| o.drawn) {
                let effect = overlay.effect;
                let key = (device, overlay.rule);
                let before = self.noted.get(&key);
                if before.is_some_and(|b| b.effect == effect) {
                    continue;
                }
                let tried = self.listed[&device]
                    .iter()
                    .any(|l| l.occurrence.rule == key.1 && l.occurrence.tried);
                let cause = cause_of(rules, &key.1, &effect, tried);
                let change = match before {
                    None => activity::Change::LayerAdded {
                        effect: effect.clone(),
                    },
                    Some(_) => activity::Change::LayerChanged {
                        effect: effect.clone(),
                    },
                };
                came.push((device, change, cause.clone()));
                self.noted.insert(key, Noted { effect, cause });
            }
        }
        came
    }

    /// Someone ended the rules' layers on `device`: their effects, which no tick
    /// says again.
    fn forget_noted(&mut self, device: DeviceRef) -> Vec<String> {
        let mut effects = Vec::new();
        self.noted.retain(|(on, _), noted| {
            let stays = *on != device;
            if !stays {
                effects.push(noted.effect.clone());
            }
            stays
        });
        effects
    }

    /// Follows a renamed effect: a tick reading its rules under the new name
    /// finds what draws it as they say, and does not start it again.
    fn rename(&mut self, from: &str, to: &str) {
        let shows = self.running.values_mut().map(|r| &mut r.interruption);
        let layers = self.listed.values_mut().flatten();
        shows
            .chain(layers.map(|l| &mut l.occurrence))
            .for_each(|o| o.rename(from, to));
        for noted in self.noted.values_mut().filter(|n| n.effect == from) {
            to.clone_into(&mut noted.effect);
        }
        let layers = self.noted.values_mut().map(|n| &mut n.cause);
        let shows = self.running.values_mut().map(|r| &mut r.cause);
        layers.chain(shows).for_each(|c| c.rename(from, to));
    }

    /// The rules' layers listed no more since this was last asked. One under a
    /// rule that interrupts is hidden, not gone: it is asked again once that one
    /// is over. A rule tried is above them all. Of a device that closed, nothing
    /// is said.
    fn went<Tz: TimeZone>(
        &mut self,
        engine: &Engine,
        open: &HashSet<DeviceRef>,
        moment: &Moment<Tz>,
    ) -> Vec<Drawn> {
        let listed = self.overlays(engine);
        let place = |id: &str| moment.rules.iter().position(|r| r.id == id);
        let mut went = Vec::new();
        let mut noted = std::mem::take(&mut self.noted);
        noted.retain(|(device, rule), noted| {
            if !open.contains(device) {
                return false;
            }
            let over = self.running.get(device).map(|r| &r.interruption);
            let hidden = over.is_some_and(|o| o.tried || place(rule) > place(&o.rule));
            let stays = listed
                .get(device)
                .is_some_and(|l| l.iter().any(|o| &o.rule == rule));
            if stays || hidden {
                return true;
            }
            let change = activity::Change::LayerRemoved {
                effect: noted.effect.clone(),
            };
            went.push((*device, change, noted.cause.over()));
            false
        });
        self.noted = noted;
        went
    }

    /// Tries the rule `id` at `now`: the gesture wins over a try of it ended
    /// before. The rule's own run, when it was dismissed, stays so once the try
    /// is over (#456).
    fn try_rule(&mut self, id: &str, now: i64) {
        self.dismissed
            .retain(|run, _| !(run.tried && run.rule == id));
        self.tried.insert(id.to_owned(), now);
    }

    /// Tries whose occurrence is over — or whose rule is gone — are dropped, and
    /// so are dismissals and failures older than a day, and dismissals of a visit
    /// that is over.
    fn forget_old(&mut self, rules: &[Rule], now: i64) {
        self.tried.retain(|id, since| {
            rules
                .iter()
                .find(|r| &r.id == id)
                .is_some_and(|r| now < *since + i64::from(r.lasts.seconds) * 1000)
        });
        let visit = self.front.settled().map(|v| v.number);
        self.dismissed.retain(|run, until| match run.visit {
            Some(_) => run.visit == visit,
            None => now - *until < DAY_MS,
        });
        self.failed.retain(|_, failed| now - failed.seen < DAY_MS);
    }
}

/// The firmware effect a rule's `hardware:` id names, or `None` for an effect
/// from the library.
///
/// The Wave's direction and speed are the only ones surveyed, the same the
/// gallery uses (`src/composables/useEffects.ts`): offering others would be
/// inventing a scale.
fn hardware(id: &str) -> Option<&str> {
    id.starts_with("hardware:").then_some(id)
}

/// What a rule shows, ready to take a device over. Until it does, what runs
/// there goes on: a rule whose effect cannot start costs it nothing (#455).
enum Ready {
    /// An effect of its firmware, which it has.
    Firmware,
    Effect(Box<Candidate>),
}

fn ready(app: &AppHandle, device: DeviceRef, show: &Show) -> CmdResult<Ready> {
    match hardware(&show.effect) {
        Some(effect) => {
            let state = app.state::<AppState>();
            let colours = crate::colours_of(&show.params);
            crate::with_keyboard(&state, device, |kb| Ok(kb.check_effect(effect, &colours)?))?;
            Ok(Ready::Firmware)
        }
        None => {
            let (params, bindings) = (Some(&show.params), show.bindings.clone());
            crate::runtime::prepare_rule(app, device, &show.effect, params, bindings)
                .map(|candidate| Ready::Effect(Box::new(candidate)))
        }
    }
}

/// Puts a rule's effect on a device.
fn interrupt(
    app: &AppHandle,
    device: DeviceRef,
    interruption: Occurrence,
    ready: Ready,
    rules: &[Rule],
) {
    let What::Show(show) = interruption.what.clone() else {
        return;
    };
    let (Some(automations), Some(state)) =
        (app.try_state::<Automations>(), app.try_state::<AppState>())
    else {
        return;
    };
    let run = Run::of(device, &interruption);
    let carried = {
        let tables = automations.tables.lock().unwrap();
        // Someone acted on the device between the decision and now: their
        // gesture wins.
        let dismissed = tables
            .dismissed
            .get(&run)
            .is_some_and(|until| run.goes_on(interruption.since, *until));
        if dismissed {
            return;
        }
        tables.running.get(&device).map(|r| r.resting.clone())
    };
    let resting = carried.unwrap_or_else(|| resting_state(app, &state, device));

    // On a split device the rule's effect runs over all of it, the regions set
    // aside and their follows still scaling their lights: see
    // [`crate::runtime::prepare_rule`].
    let started = match ready {
        Ready::Firmware => {
            // The loop stops first, and is awaited: its next frame would light
            // up again what the firmware was just told to do.
            state.engine.stop(device);
            let colours = crate::colours_of(&show.params);
            crate::with_keyboard(&state, device, |kb| {
                Ok(kb.set_effect(&show.effect, &colours)?)
            })
        }
        Ready::Effect(candidate) => {
            state.engine.commit(device, *candidate);
            Ok(())
        }
    };

    let name = name_of(rules, &interruption.rule);
    let cause = cause_of(rules, &interruption.rule, &show.effect, interruption.tried);
    let mut tables = automations.tables.lock().unwrap();
    match started {
        Ok(()) => {
            tracing::info!(
                device = %device,
                rule = %interruption.rule,
                effect = %show.effect,
                "a rule interrupts the device"
            );
            tables.running.insert(
                device,
                Running {
                    interruption,
                    name,
                    resting,
                    continued: false,
                    cause: cause.clone(),
                },
            );
            drop(tables);
            let effect = show.effect;
            activity::record(
                app,
                device,
                None,
                activity::Change::Effect { effect },
                cause,
            );
        }
        Err(e) => {
            tracing::warn!(
                device = %device,
                rule = %interruption.rule,
                effect = %show.effect,
                "a rule could not interrupt the device: {e}"
            );
            let now = chrono::Local::now().timestamp_millis();
            tables.fail(device, &interruption, now);
        }
    }
}

/// What the device runs now, before a first interruption: see [`Resting`].
///
/// A split device's resting state is always its regions: when the rule ends,
/// every region starts its applied effect again (`docs/design/regions.md` §4).
fn resting_state(app: &AppHandle, state: &AppState, device: DeviceRef) -> Resting {
    if crate::is_split(app, device).unwrap_or(false) {
        return Resting::Applied;
    }
    let host_loop = state
        .engine
        .device_status()
        .into_iter()
        .any(|s| s.device == device && s.status.running);
    if host_loop {
        return Resting::Applied;
    }
    let read = crate::with_keyboard(state, device, |kb| {
        kb.current_effect().map_err(Failure::unexpected)
    });
    match read {
        // Host-controlled with no loop is a frozen frame, not a resting state,
        // and the family already leaves it unnamed.
        Ok(effect) => Resting::Firmware(effect),
        Err(e) => {
            tracing::info!(device = %device, "firmware effect not read before interrupting: {e}");
            Resting::Firmware(None)
        }
    }
}

/// Ends the interruption on a device and gives it its resting state back, `by`
/// someone or by its rule, over.
fn give_back(app: &AppHandle, device: DeviceRef, by: Option<Cause>) {
    let (Some(automations), Some(state)) =
        (app.try_state::<Automations>(), app.try_state::<AppState>())
    else {
        return;
    };
    let Some(running) = automations.tables.lock().unwrap().running.remove(&device) else {
        return;
    };

    let mut back = None;
    let restored = match running.resting {
        // The regions, each with its applied effect, its time from zero.
        Resting::Applied if crate::is_split(app, device).unwrap_or(false) => {
            crate::runtime::run_regions(app, device)
        }
        Resting::Applied => match crate::storage::store(app).and_then(|s| s.read_settings()) {
            // The applied effect with its layers, each from zero: the rule's
            // effect was no base of the device's.
            Ok(settings) => match settings.active_effect(device.vid, device.pid) {
                Some(effect) => {
                    back = Some(effect.to_owned());
                    crate::runtime::run_applied_with(
                        app,
                        device,
                        effect,
                        settings.effect_params(device.vid, device.pid, effect),
                        settings.effect_bindings(device.vid, device.pid, effect),
                    )
                }
                // Stopped meanwhile from elsewhere: nothing to go back to
                // but its layers, over black, if it has any.
                None => crate::runtime::run_stack(app, device, None),
            },
            Err(e) => Err(e),
        },
        Resting::Firmware(effect) => {
            let effect = effect.unwrap_or_else(|| crate::OFF.to_owned());
            state.engine.stop(device);
            back = Some(effect.clone());
            crate::with_keyboard(&state, device, |kb| {
                // No colour: this is an effect **read back** from a device, and
                // only the family that can be asked has one — none of its
                // effects paints a colour the application chose.
                Ok(kb.set_effect(&effect, &[])?)
            })
        }
    };

    match restored {
        Ok(()) => {
            tracing::info!(
                device = %device,
                rule = %running.interruption.rule,
                "the rule gives the device back"
            );
            let change = activity::Change::Back { effect: back };
            let by = by.unwrap_or_else(|| running.cause.over());
            activity::record(app, device, None, change, by);
        }
        Err(e) => {
            // The rule's effect must not keep running as if it still applied.
            state.engine.stop(device);
            tracing::warn!(
                device = %device,
                rule = %running.interruption.rule,
                "the device was not given back its effect: {e}"
            );
        }
    }
}

/// The occurrences under way on `device` now, for a gesture to dismiss. Empty
/// when the rules could not be read: the gesture then ends the one on screen.
fn under_way_now(
    tables: &Tables,
    device: DeviceRef,
    read: CmdResult<(Vec<Rule>, bool)>,
    signals: &BTreeMap<String, Held>,
) -> Vec<Occurrence> {
    match read {
        Ok((rules, paused)) => resolver::active(
            &Context {
                now: chrono::Local::now(),
                rules: &rules,
                paused,
                tried: &tables.tried,
                idle: crate::idle::idle_ms(),
                signals,
                waits: &tables.waits,
                front: tables.front.settled(),
            },
            device,
        ),
        Err(e) => {
            tracing::debug!(
                device = %device,
                "only the rule on screen is dismissed, settings not read: {e}"
            );
            Vec::new()
        }
    }
}

/// Dismisses the runs `under_way` on `device` and the one on screen, and
/// returns whether there was one.
///
/// Every run, not the one on screen: a lower rule under way — the night under
/// the hourly clock — would otherwise take the device back at the next tick, a
/// second after someone acted on it.
fn dismiss_runs(
    tables: &mut Tables,
    device: DeviceRef,
    under_way: impl IntoIterator<Item = Occurrence>,
) -> bool {
    let on_screen = tables
        .running
        .get(&device)
        .map(|r| (Run::of(device, &r.interruption), r.interruption.until));
    let was_on_screen = on_screen.is_some();
    let mut ended: Vec<(Run, i64)> = under_way
        .into_iter()
        .map(|o| (Run::of(device, &o), o.until))
        .collect();
    // The one on screen may be under way no more: over since the last tick, or
    // the rules could not be read. While it is, its end is the one just read:
    // the rule may have been shortened since it took the screen.
    ended.extend(on_screen.filter(|(shown, _)| ended.iter().all(|(run, _)| run != shown)));
    for (run, until) in ended {
        let end = tables.dismissed.entry(run).or_insert(until);
        *end = (*end).max(until);
    }
    was_on_screen
}

/// [`dismiss_runs`] for the rules that interrupt, their layers left alone.
fn dismiss_shown(tables: &mut Tables, device: DeviceRef, under_way: Vec<Occurrence>) -> bool {
    let shown = under_way.into_iter().filter(|o| o.layer().is_none());
    dismiss_runs(tables, device, shown)
}

/// Ends the interruption on `device` because someone acted on it — applied an
/// effect, stopped it, turned it off. It gives nothing back: what they did takes
/// its place. The rules come back after their runs. A rule's layer is no
/// interruption: it goes on, over what they did.
pub(crate) fn dismiss(app: &AppHandle, device: DeviceRef) {
    let Some(automations) = app.try_state::<Automations>() else {
        return;
    };
    // Read before taking the lock, which is never held across a disk access.
    let read = read_rules(app);
    let signals = crate::signals::held(app);
    let mut tables = automations.tables.lock().unwrap();
    let under_way = under_way_now(&tables, device, read, &signals);
    if dismiss_shown(&mut tables, device, under_way) {
        if let Some(running) = tables.running.remove(&device) {
            tracing::info!(
                device = %device,
                rule = %running.interruption.rule,
                "an interruption ends, someone acted on the device"
            );
        }
    }
}

/// The effect a rule that interrupts `device` shows right now.
pub(crate) fn shown(app: &AppHandle, device: DeviceRef) -> Option<String> {
    let automations = app.try_state::<Automations>()?;
    let tables = automations.tables.lock().unwrap();
    let running = tables.running.get(&device)?;
    Some(running.interruption.effect().to_owned())
}

/// Whether a rule interrupts `device` right now.
pub(crate) fn interrupts(app: &AppHandle, device: DeviceRef) -> bool {
    app.try_state::<Automations>()
        .is_some_and(|a| a.tables.lock().unwrap().running.contains_key(&device))
}

impl Running {
    fn status(&self) -> InterruptionStatus {
        InterruptionStatus {
            rule: self.interruption.rule.clone(),
            name: self.name.clone(),
            effect: self.interruption.effect().to_owned(),
            until: end_of(&self.interruption, self.continued),
        }
    }
}

impl Listed {
    fn is(&self, overlay: &Arc<Overlay>) -> bool {
        Arc::ptr_eq(&self.overlay, overlay)
    }

    /// It stopped on its own.
    fn failed(&self) -> bool {
        self.overlay.failed()
    }

    fn status(&self) -> OverlayStatus {
        OverlayStatus {
            rule: self.occurrence.rule.clone(),
            name: self.name.clone(),
            effect: self.overlay.effect(),
            until: end_of(&self.occurrence, self.continued),
            drawn: self.overlay.drawn(),
        }
    }
}

/// When a run ends, for whoever reads it: unknown while occurrences keep
/// following one another, or while its trigger holds.
fn end_of(occurrence: &Occurrence, continued: bool) -> Option<i64> {
    (!continued && !occurrence.open).then_some(occurrence.until)
}

/// Adds what the rules do to an engine report. A device a firmware effect
/// interrupts, or where a layer waits, may have no loop, hence no entry yet: it
/// gets one, so the window can still say what happens to it.
pub(crate) fn annotate(app: &AppHandle, devices: &mut Vec<DeviceEngineStatus>) {
    let Some(automations) = app.try_state::<Automations>() else {
        return;
    };
    let state = app.state::<AppState>();
    let tables = automations.tables.lock().unwrap();
    tables.annotate(&state.engine, devices);
}

impl Tables {
    fn annotate(&self, engine: &Engine, devices: &mut Vec<DeviceEngineStatus>) {
        for (&device, running) in &self.running {
            entry(devices, device).interruption = Some(running.status());
        }
        for (device, overlays) in self.overlays(engine) {
            entry(devices, device).overlays = overlays;
        }
    }
}

/// The status of `device` in a report, added when it has none.
fn entry(devices: &mut Vec<DeviceEngineStatus>, device: DeviceRef) -> &mut EngineStatus {
    let at = devices.iter().position(|d| d.device == device);
    let at = at.unwrap_or_else(|| {
        devices.push(DeviceEngineStatus {
            device,
            status: EngineStatus::default(),
        });
        devices.len() - 1
    });
    &mut devices[at].status
}

// ---------------------------------------------------------------- commands

/// Resume: ends what the rules do on a device now, the layers they draw
/// included, and gives it back its resting state if one interrupted it. The
/// rules under way come back after their runs.
#[tauri::command]
pub fn resume_device(app: AppHandle, device: DeviceRef) {
    resume(&app, device, Cause::Window);
}

/// [`resume_device`], from the window or the tray.
pub(crate) fn resume(app: &AppHandle, device: DeviceRef, by: Cause) {
    if let Some(automations) = app.try_state::<Automations>() {
        let read = read_rules(app);
        let signals = crate::signals::held(app);
        let mark = Mark::now(chrono::Local::now().timestamp_millis());
        let engine = &app.state::<AppState>().engine;
        let under_way = |tables: &Tables| under_way_now(tables, device, read, &signals);
        let ended = automations.end_all(engine, device, under_way, mark);
        for effect in ended {
            let change = activity::Change::LayerRemoved { effect };
            activity::record(app, device, None, change, by.clone());
        }
    }
    give_back(app, device, Some(by));
    crate::tray::refresh(app);
    crate::tray::notify_state_changed(app);
}

/// Pause automations, or turn them back on. Paused, whatever the rules do ends at
/// the next tick — now, since the scheduler is woken.
#[tauri::command]
pub fn set_automations_paused(app: AppHandle, paused: bool) -> CmdResult<()> {
    let store = crate::storage::store(&app)?;
    let mut settings = store.read_settings()?;
    if settings.preferences.automations_paused != paused {
        settings.preferences.automations_paused = paused;
        store.write_settings(&settings)?;
        tracing::info!(paused, "automations paused or resumed");
    }
    wake(&app);
    Ok(())
}

/// Renames an effect wherever it runs, and in what is known of the rules:
/// between the two, the scheduler would see another effect.
pub(crate) fn rename_effect(app: &AppHandle, engine: &Engine, from: &str, to: &str) {
    let automations = app.try_state::<Automations>();
    let mut tables = automations.as_ref().map(|a| a.tables.lock().unwrap());
    engine.rename_everywhere(from, to);
    if let Some(tables) = &mut tables {
        tables.rename(from, to);
    }
}

/// Replaces the rules, in the order given, which is their priority.
///
/// Each is checked first: the interface builds complete rules, and one it could
/// not is a mistake to show rather than a rule to write and ignore — an
/// expression typed in the advanced field that is not cron, most of all. A broken
/// rule already in the file and sent back **unchanged** passes: it stays as
/// written, and does nothing, rather than blocking every other edit.
#[tauri::command]
pub fn set_rules(app: AppHandle, rules: Vec<serde_json::Value>) -> CmdResult<()> {
    let store = crate::storage::store(&app)?;
    let mut settings = store.read_settings()?;
    check_rules(&rules, &settings.rules)?;
    settings.rules = rules;
    store.write_settings(&settings)?;
    wake(&app);
    Ok(())
}

/// Whether `rules` may take the place of those `kept` in the file: see
/// [`set_rules`].
fn check_rules(rules: &[serde_json::Value], kept: &[serde_json::Value]) -> CmdResult<()> {
    let already: HashSet<String> = kept.iter().map(ToString::to_string).collect();
    for (raw, parsed) in rules.iter().zip(resolver::parse(rules)) {
        if let Err(error) = parsed {
            if already.contains(&raw.to_string()) {
                continue;
            }
            let name = raw
                .get("name")
                .and_then(|n| n.as_str())
                .filter(|n| !n.is_empty())
                .or_else(|| raw.get("id").and_then(|i| i.as_str()))
                .unwrap_or_default();
            return Err(Failure::new("ruleInvalid")
                .with("name", name)
                .with("error", error));
        }
    }
    Ok(())
}

/// Try: runs a rule once, now, for its duration — switched on or not, paused or
/// not. What the rule does is seen before waiting for the hour.
#[tauri::command]
pub fn try_rule(app: AppHandle, id: String) -> CmdResult<()> {
    let settings = crate::storage::store(&app)?.read_settings()?;
    let known = settings
        .rules()
        .into_iter()
        .any(|r| r.is_ok_and(|r| r.id == id));
    if !known {
        return Err(Failure::new("ruleNotFound").with("name", &id));
    }
    if let Some(automations) = app.try_state::<Automations>() {
        let now = chrono::Local::now().timestamp_millis();
        automations.tables.lock().unwrap().try_rule(&id, now);
    }
    wake(&app);
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    pub(crate) use super::resolver::Rule;
    use super::*;
    use crate::runtime::presses::Presses;

    pub(crate) const KEYBOARD: DeviceRef = DeviceRef {
        vid: 0x1532,
        pid: 0x0292,
    };

    fn occurrence(rule: &str, since: i64, until: i64) -> Occurrence {
        Occurrence {
            rule: rule.into(),
            what: What::Show(Show {
                effect: "shipped:Clock".into(),
                params: serde_json::Map::new(),
                bindings: crate::runtime::Bindings::new(),
            }),
            since,
            until,
            open: false,
            tried: false,
            waits: false,
            visit: None,
        }
    }

    /// The rule interrupting [`KEYBOARD`] given these occurrences.
    fn interrupting(
        under_way: Vec<Occurrence>,
        dismissed: &mut HashMap<Run, i64>,
    ) -> Option<String> {
        let answer = choose(under_way, KEYBOARD, dismissed, |_| true);
        answer.interruption.map(|o| o.rule)
    }

    /// The rule's own run on [`KEYBOARD`].
    fn run(rule: &str) -> Run {
        Run::of(KEYBOARD, &occurrence(rule, 0, 0))
    }

    fn running(rule: &str, since: i64, until: i64) -> Running {
        Running {
            interruption: occurrence(rule, since, until),
            name: String::new(),
            resting: Resting::Applied,
            continued: false,
            cause: Cause::Resumed,
        }
    }

    /// Every light of its layout in `params.r`, `params.g` and `params.b`.
    const PAINTS: &str = r#"export default {
        params: { r: { kind: 'number', label: 'Red', min: 0, max: 255, default: 0 } },
        render({ layout, frame, params }) {
            const colour = { r: Number(params.r ?? 0), g: Number(params.g ?? 0), b: Number(params.b ?? 0) }
            for (const key of layout.keys) frame.set(key, colour)
        },
    }"#;

    /// A scheduler with its engine, and what the application would give it:
    /// rules, signals and a clock, turned by the test. [`KEYBOARD`] is open.
    pub(crate) struct Desk {
        pub automations: Automations,
        pub engine: Engine,
        pub rules: Vec<Rule>,
        pub signals: BTreeMap<String, Held>,
        pub now: i64,
        pub open: HashSet<DeviceRef>,
        /// The code of the effects rules name; any other one is [`PAINTS`].
        pub effects: HashMap<&'static str, &'static str>,
        /// Effects read since the last look, by the rule asking.
        pub read: Vec<String>,
        /// What was asked of the devices, and how many overlays the engine held
        /// at that instant.
        acted: Vec<Change>,
        over_change: Vec<usize>,
        /// What the last tick added to the list of changes, and how much of it
        /// before the last change of a device.
        told: Vec<Drawn>,
        told_first: usize,
        pub paused: bool,
        pub idle: Option<i64>,
        /// Whether this system reads keys.
        pub keys: bool,
        /// The program in front, and how many times it was asked.
        front: Option<&'static str>,
        looks: std::cell::Cell<usize>,
        /// How long after the tick began it was read, in ms.
        read_after: u64,
        /// The clock nobody sets, and what each tick adds to both, in ms.
        at: Instant,
        step: u64,
        presses: Arc<Presses>,
        /// Gives what [`Self::engine`] writes to. Without it, what a rule shows
        /// runs nowhere.
        pub out: Option<Box<dyn Fn() -> Box<dyn crate::runtime::DeviceOut>>>,
        /// The layout of an open device.
        pub layout: fn(DeviceRef) -> Option<&'static Layout>,
    }

    /// A rule under way while the signal of its name is held, with `branch`.
    pub(crate) fn held(id: &str, branch: serde_json::Value) -> Rule {
        let mut raw = serde_json::json!({
            "id": id, "name": id, "enabled": true,
            "devices": [{ "vid": KEYBOARD.vid, "pid": KEYBOARD.pid }],
            "when": { "kind": "signal", "name": id, "equals": "" },
            "for": { "seconds": 5 }
        });
        for (key, value) in branch.as_object().unwrap() {
            raw[key] = value.clone();
        }
        let rule = resolver::parse(&[raw]).remove(0);
        rule.unwrap_or_else(|e| panic!("{branch}: {e}"))
    }

    pub(crate) fn drawing(id: &str) -> Rule {
        held(id, serde_json::json!({ "layer": { "effect": "paints" } }))
    }

    fn showing(id: &str) -> Rule {
        held(id, serde_json::json!({ "show": { "effect": "paints" } }))
    }

    impl Desk {
        /// `rules`, each with its signal held since the first second.
        pub fn new(rules: Vec<Rule>) -> Self {
            let mut desk = Self {
                automations: Automations::default(),
                engine: Engine::default(),
                rules: Vec::new(),
                signals: BTreeMap::new(),
                now: 1_000,
                open: HashSet::from([KEYBOARD]),
                effects: HashMap::new(),
                read: Vec::new(),
                acted: Vec::new(),
                over_change: Vec::new(),
                told: Vec::new(),
                told_first: 0,
                paused: false,
                idle: None,
                keys: true,
                front: None,
                looks: std::cell::Cell::new(0),
                read_after: 0,
                at: Instant::now(),
                step: 1_000,
                presses: Presses::manual(),
                out: None,
                layout: |device| crate::find_layout(device).ok(),
            };
            for rule in &rules {
                desk.hold(&rule.id, 1_000);
            }
            desk.rules = rules;
            desk
        }

        pub fn hold(&mut self, signal: &str, since: i64) {
            let held = Held {
                value: crate::signals::store::Scalar::Flag(true),
                since,
                received: since,
                receipt: crate::signals::store::receive(),
                expires: None,
            };
            self.signals.insert(signal.into(), held);
        }

        fn tick(&mut self) -> Ticked {
            let epoch = self.engine.overlays().epoch();
            self.tick_from(epoch, |_, _| {})
        }

        /// A second later, a tick that began at `epoch`; `meanwhile` happens
        /// while it reads an effect.
        fn tick_from(&mut self, epoch: u64, meanwhile: impl Fn(&Automations, &Engine)) -> Ticked {
            self.now += self.step as i64;
            self.at += Duration::from_millis(self.step);
            let Self {
                automations,
                engine,
                rules,
                signals,
                now,
                open,
                effects,
                read,
                acted,
                over_change,
                told,
                told_first,
                paused,
                idle,
                keys,
                front,
                looks,
                read_after,
                at,
                step: _,
                presses,
                out,
                layout,
            } = self;
            let moment = Moment {
                now: chrono::Utc.timestamp_millis_opt(*now).unwrap(),
                rules,
                paused: *paused,
                idle: *idle,
                signals,
                keys: *keys,
                front: &|| {
                    looks.set(looks.get() + 1);
                    let at = *at + Duration::from_millis(*read_after);
                    (front.map(String::from), at)
                },
            };
            read.clear();
            let told = std::cell::RefCell::new({
                told.clear();
                told
            });
            let ticked = automations.tick(
                engine,
                epoch,
                &moment,
                open,
                &mut Hands {
                    layout: &|device| layout(device),
                    prepare: &mut |rule, layer, _| {
                        read.push(rule.to_owned());
                        meanwhile(automations, engine);
                        match layer.effect.as_str() {
                            "broken" => return Err(Failure::new("effectBroken")),
                            "unread" => return Err(Failure::unexpected("disk")),
                            "changed" => return Err(Failure::new("effectNotCompiled")),
                            _ => {}
                        }
                        let spec = crate::layers::LayerSpec::from(layer);
                        Ok(LayerStart {
                            id: rule.to_owned(),
                            start: crate::runtime::EffectStart {
                                effect_id: layer.effect.clone(),
                                js: effects
                                    .get(&*layer.effect)
                                    .copied()
                                    .unwrap_or(PAINTS)
                                    .into(),
                                params: serde_json::to_string(&layer.params).unwrap(),
                                bindings: layer.bindings.clone(),
                            },
                            mask: layer.mask(),
                            look: spec.look().checked().expect("a look"),
                            unreadable: None,
                        })
                    },
                    ready: &mut |device, show| {
                        let Some(out) = out else {
                            if show.effect == "broken" {
                                return Err(Failure::new("effectBroken"));
                            }
                            return Ok(Ready::Firmware);
                        };
                        let start = crate::runtime::EffectStart {
                            effect_id: show.effect.clone(),
                            js: effects.get(&*show.effect).copied().unwrap_or(PAINTS).into(),
                            params: serde_json::to_string(&show.params).unwrap(),
                            bindings: show.bindings.clone(),
                        };
                        let layout = layout(device).expect("a layout");
                        engine
                            .prepare(device, start, layout, out(), false)
                            .map(|candidate| Ready::Effect(Box::new(candidate)))
                            .map_err(|e| crate::runtime::not_started(&show.effect, e))
                    },
                    tell: &mut |drawn| told.borrow_mut().push(drawn),
                    // What `interrupt` and `give_back` keep, without a device.
                    act: &mut |device, change, ready| {
                        *told_first = told.borrow().len();
                        if let Some(Ready::Effect(candidate)) = ready {
                            engine.commit(device, *candidate);
                        }
                        let mut tables = automations.tables.lock().unwrap();
                        match &change {
                            Change::Interrupt(occurrence) => {
                                let running = Running {
                                    interruption: (**occurrence).clone(),
                                    name: name_of(rules, &occurrence.rule),
                                    resting: Resting::Applied,
                                    continued: false,
                                    cause: Cause::Resumed,
                                };
                                tables.running.insert(device, running);
                            }
                            Change::GiveBack => {
                                tables.running.remove(&device);
                            }
                        }
                        over_change.push(engine.overlays().of(device).len());
                        acted.push(change);
                    },
                },
            );
            automations.follow_keys(engine, || presses.listen(|_| {}));
            ticked
        }

        /// A tick, for a test of the engine.
        pub fn next(&mut self) {
            assert!(!self.tick().late);
        }

        /// Ticks until one is not followed by another at once.
        pub fn settle(&mut self) {
            assert!((0..3).any(|_| !self.tick().late), "never settles");
        }

        /// How many times a device changed hands.
        pub fn changes(&self) -> usize {
            self.acted.len()
        }

        /// The occurrences under way, as a gesture reads them.
        fn under_way(&self, tables: &Tables) -> Vec<Occurrence> {
            resolver::active(
                &Context {
                    now: chrono::Utc.timestamp_millis_opt(self.now).unwrap(),
                    rules: &self.rules,
                    paused: false,
                    tried: &tables.tried,
                    idle: None,
                    signals: &self.signals,
                    waits: &tables.waits,
                    front: tables.front.settled(),
                },
                KEYBOARD,
            )
        }

        /// What [`resume_device`] does to the tables and the engine.
        pub fn resume(&self) {
            let mark = Mark::now(self.now);
            let under_way = |tables: &Tables| self.under_way(tables);
            self.automations
                .end_all(&self.engine, KEYBOARD, under_way, mark);
        }

        pub fn try_rule(&self, id: &str) {
            let mut tables = self.automations.tables.lock().unwrap();
            tables.try_rule(id, self.now);
        }

        fn status(&self) -> EngineStatus {
            let mut devices = self.engine.device_status();
            let tables = self.automations.tables.lock().unwrap();
            tables.annotate(&self.engine, &mut devices);
            devices
                .into_iter()
                .find(|d| d.device == KEYBOARD)
                .map(|d| d.status)
                .unwrap_or_default()
        }

        /// The rules listed as drawing over [`KEYBOARD`], the first on top.
        fn listed(&self) -> Vec<String> {
            let overlays = self.status().overlays;
            overlays.into_iter().map(|o| o.rule).collect()
        }

        pub fn interrupted_by(&self) -> Option<String> {
            self.status().interruption.map(|i| i.rule)
        }

        pub fn overlays(&self) -> Vec<Arc<Overlay>> {
            self.engine.overlays().of(KEYBOARD)
        }

        /// The open devices take a frame with what is wanted on each, and the
        /// scheduler hears of it.
        fn shown(&mut self) {
            for &device in &self.open {
                let table = self.engine.overlays();
                table.took(device, 1, &table.of(device));
            }
            let presses = Arc::clone(&self.presses);
            self.automations
                .follow_keys(&self.engine, || presses.listen(|_| {}));
        }

        /// `scancode` goes down on `device`, `after` from now; whether it ended
        /// something.
        fn press_after(&self, device: DeviceRef, scancode: u16, after: Duration) -> bool {
            let press = Press {
                at: Instant::now() + after,
                scancode,
                device: Some((device.vid, device.pid)),
            };
            let mark = Mark::now(self.now);
            self.automations.pressed(&self.engine, press, mark)
        }

        /// The same once someone had the time to see the layer.
        pub fn press(&self, device: DeviceRef, scancode: u16) -> bool {
            self.press_after(device, scancode, crate::runtime::overlays::GRACE)
        }

        /// A tick `seconds` after the last one.
        fn later(&mut self, seconds: i64) {
            self.now += (seconds - 1) * 1_000;
            self.tick();
        }
    }

    const W: u16 = 0x11;
    const ESCAPE: u16 = 0x01;
    const SPACE: u16 = 0x39;

    /// A rule that lasts until a press, flashed by the signal of its name on
    /// the keys W, A, S and D, with `branch`.
    pub(crate) fn waiting(id: &str, branch: serde_json::Value) -> Rule {
        let mut raw = serde_json::json!({
            "when": { "kind": "signal", "name": id, "equals": "", "hold": false },
            "layer": { "effect": "paints", "mask": { "group": "wasd" } },
            "for": { "seconds": 5, "untilPressed": true },
        });
        for (key, value) in branch.as_object().unwrap() {
            raw[key] = value.clone();
        }
        held(id, raw)
    }

    fn until_pressed(id: &str) -> Rule {
        waiting(id, serde_json::json!({}))
    }

    /// [`KEYBOARD`] and `other`, which has `layout`.
    fn on_both(rule: Rule, other: DeviceRef) -> Rule {
        Rule {
            devices: vec![KEYBOARD, other],
            ..rule
        }
    }

    /// A second keyboard, with the keys of the first.
    const SECOND: DeviceRef = DeviceRef {
        vid: 0x1532,
        pid: 0x0001,
    };
    /// Lights and no key.
    const LIGHTS: DeviceRef = DeviceRef {
        vid: 0x187C,
        pid: 0x0550,
    };

    fn boards(device: DeviceRef) -> Option<&'static Layout> {
        if device == LIGHTS {
            return candeo_device::definition::builtin_layout("alienware-17-r5-zones.json");
        }
        crate::find_layout(KEYBOARD).ok()
    }

    /// It stays after its seconds, whatever becomes of its signal, and another
    /// occurrence goes on with the same effect. What comes after a press is new.
    #[test]
    fn a_layer_waits_for_a_press() {
        let mut desk = Desk::new(vec![until_pressed("a")]);
        desk.tick();
        desk.shown();
        let first = desk.overlays();
        assert_eq!(desk.listed(), ["a"]);
        assert_eq!(desk.status().overlays[0].until, None, "no end to announce");

        desk.later(10);
        desk.signals.get_mut("a").unwrap().value = crate::signals::store::Scalar::Flag(false);
        desk.later(10);
        desk.signals.clear();
        desk.later(600);
        desk.hold("a", desk.now);
        desk.tick();
        assert!(Arc::ptr_eq(&first[0], &desk.overlays()[0]), "started again");
        desk.signals.clear();
        desk.later(60);
        assert!(Arc::ptr_eq(&first[0], &desk.overlays()[0]));

        assert!(desk.press(KEYBOARD, W));
        assert!(desk.overlays().is_empty(), "before the next look");
        desk.tick();
        assert_eq!(desk.listed(), [""; 0]);

        // Rung again within the second, by the same millisecond of the clock.
        desk.hold("a", desk.now);
        desk.tick();
        assert_eq!(desk.listed(), ["a"]);
        desk.shown();
        assert!(desk.press(KEYBOARD, W));
        desk.tick();
        assert_eq!(desk.listed(), [""; 0], "what was ended does not come back");
    }

    /// An occurrence and a press the scheduler reads at once: the one received
    /// after the press stays, the one before goes with it.
    #[test]
    fn a_press_ends_what_came_before_it() {
        let mut desk = Desk::new(vec![until_pressed("a")]);
        desk.tick();
        desk.shown();
        desk.hold("a", desk.now);
        assert!(desk.press(KEYBOARD, W));
        desk.tick();
        assert_eq!(desk.listed(), [""; 0]);

        desk.hold("a", desk.now);
        desk.tick();
        desk.shown();
        assert!(desk.press(KEYBOARD, W));
        desk.hold("a", desk.now);
        desk.tick();
        assert_eq!(desk.listed(), ["a"]);

        // Read by the scheduler already, while the press was on its way.
        desk.shown();
        let mark = Mark::now(desk.now);
        desk.hold("a", desk.now);
        desk.tick();
        let press = Press {
            at: Instant::now() + crate::runtime::overlays::GRACE,
            scancode: W,
            device: Some((KEYBOARD.vid, KEYBOARD.pid)),
        };
        desk.automations.pressed(&desk.engine, press, mark);
        desk.tick();
        assert_eq!(desk.listed(), ["a"]);
    }

    /// A list made before the press does not bring the layer back.
    #[test]
    fn a_press_while_the_scheduler_decides_is_not_undone() {
        let mut desk = Desk::new(vec![until_pressed("a")]);
        desk.tick();
        desk.shown();
        let epoch = desk.engine.overlays().epoch();
        assert!(desk.press(KEYBOARD, W));
        desk.hold("a", desk.now);
        let ticked = desk.tick_from(epoch, |_, _| {});
        assert!(ticked.late, "decided again");
        assert!(desk.overlays().is_empty());
        desk.tick();
        assert_eq!(desk.listed(), ["a"], "what came after the press");
    }

    /// On a clock: each match waits, one that was ended does not come back while
    /// a flash would still show it, and the next one is another.
    #[test]
    fn a_layer_on_a_clock_waits_for_a_press() {
        let every_minute = serde_json::json!({ "when": { "kind": "cron", "expr": "* * * * *" } });
        let mut desk = Desk::new(vec![waiting("a", every_minute)]);
        desk.now = 59_000;
        desk.tick();
        desk.shown();
        let first = desk.overlays();
        desk.later(30);
        assert_eq!(desk.listed(), ["a"]);
        assert_eq!(desk.status().overlays[0].until, None, "no end to announce");
        desk.later(35);
        assert!(Arc::ptr_eq(&first[0], &desk.overlays()[0]), "started again");
        assert!(desk.press(KEYBOARD, W));
        desk.tick();
        desk.tick();
        assert_eq!(desk.listed(), [""; 0]);
        desk.now = 179_000;
        desk.tick();
        assert_eq!(desk.listed(), ["a"]);
        desk.paused = true;
        desk.tick();
        desk.paused = false;
        desk.tick();
        assert_eq!(desk.listed(), [""; 0], "ended by the pause, same match");
    }

    /// A key it lights, on a keyboard of the model that shows it, once someone
    /// had the time to see it.
    #[test]
    fn a_press_counts_on_the_keys_and_the_keyboard_of_the_layer() {
        let mut desk = Desk::new(vec![until_pressed("a")]);
        desk.tick();
        assert!(!desk.press(KEYBOARD, W), "in no frame yet");
        desk.shown();
        let pressed = |vid, pid, after| desk.press_after(DeviceRef { vid, pid }, W, after);
        let late = Duration::from_secs(5);
        assert!(!desk.press(KEYBOARD, ESCAPE));
        assert!(!pressed(KEYBOARD.vid, KEYBOARD.pid + 1, late));
        assert!(!pressed(KEYBOARD.vid + 1, KEYBOARD.pid, late));
        assert!(!pressed(
            KEYBOARD.vid,
            KEYBOARD.pid,
            Duration::from_millis(800)
        ));
        let unnamed = Press {
            at: Instant::now() + late,
            scancode: W,
            device: None,
        };
        let mark = Mark::now(desk.now);
        assert!(!desk.automations.pressed(&desk.engine, unnamed, mark));
        assert_eq!(desk.overlays().len(), 1);
        assert!(desk.press(KEYBOARD, W));
    }

    /// The second is each device's own, and starts again when the layer comes
    /// back after being hidden.
    #[test]
    fn the_first_second_is_the_layer_s_on_that_device() {
        let mut desk = Desk::new(vec![on_both(until_pressed("a"), SECOND)]);
        desk.layout = boards;
        desk.tick();
        desk.shown();
        desk.open.insert(SECOND);
        desk.tick();
        std::thread::sleep(Duration::from_millis(300));
        desk.shown();
        let soon = Duration::from_millis(850);
        assert!(!desk.press_after(SECOND, W, soon));
        // Another layer beside it does not start the second again.
        let space = serde_json::json!({
            "layer": { "effect": "paints", "mask": { "group": "space" } }
        });
        desk.rules.push(waiting("space", space));
        desk.hold("space", desk.now);
        desk.tick();
        desk.shown();
        assert!(!desk.press_after(KEYBOARD, SPACE, soon));
        assert!(desk.press_after(KEYBOARD, W, soon));
        desk.hold("a", desk.now);
        desk.tick();
        desk.shown();
        // Edited, still there: no new second, and the keys are the new ones.
        std::thread::sleep(Duration::from_millis(500));
        let escape = serde_json::json!({
            "layer": { "effect": "paints", "mask": { "keys": ["01"] } }
        });
        let edited = std::mem::replace(&mut desk.rules[0], on_both(waiting("a", escape), SECOND));
        desk.tick();
        desk.shown();
        assert!(!desk.press_after(KEYBOARD, ESCAPE, Duration::from_millis(100)));
        let enough = Duration::from_millis(600);
        assert!(!desk.press_after(KEYBOARD, W, enough));
        assert!(desk.press_after(KEYBOARD, ESCAPE, enough));
        desk.rules[0] = edited;
        desk.hold("a", desk.now);
        desk.tick();
        desk.shown();
        // Hidden, then back.
        desk.rules.insert(0, showing("b"));
        desk.hold("b", desk.now);
        desk.tick();
        desk.shown();
        desk.signals.remove("b");
        desk.tick();
        desk.shown();
        assert!(!desk.press_after(KEYBOARD, W, soon));
        assert!(desk.press(KEYBOARD, W));
        assert!(desk.engine.overlays().of(SECOND).is_empty(), "everywhere");
        desk.tick();
        assert!(desk.engine.overlays().of(SECOND).is_empty());
    }

    /// Two layers with the key end together, and the third goes on.
    #[test]
    fn a_press_ends_every_layer_with_its_key() {
        let whole = serde_json::json!({ "layer": { "effect": "paints" } });
        let space = serde_json::json!({
            "layer": { "effect": "paints", "mask": { "group": "space" } }
        });
        let mut desk = Desk::new(vec![
            waiting("whole", whole),
            until_pressed("a"),
            waiting("space", space),
        ]);
        desk.tick();
        desk.shown();
        let space = Arc::clone(&desk.overlays()[2]);
        assert!(desk.press(KEYBOARD, W));
        desk.tick();
        assert_eq!(desk.listed(), ["space"]);
        assert!(Arc::ptr_eq(&space, &desk.overlays()[0]), "started again");
        desk.shown();
        assert!(!desk.press(KEYBOARD, W));
        assert!(desk.press(KEYBOARD, SPACE));
    }

    /// What comes while the layer cannot show waits, is ended by no press
    /// meanwhile, and shows after its seconds.
    #[test]
    fn a_hidden_layer_waits_too() {
        let mut desk = Desk::new(vec![showing("b"), until_pressed("a")]);
        desk.tick();
        desk.shown();
        assert_eq!(desk.listed(), [""; 0]);
        assert!(!desk.press(KEYBOARD, W));
        desk.signals.remove("a");
        desk.later(20);
        desk.signals.remove("b");
        desk.tick();
        assert_eq!(desk.listed(), ["a"]);

        // Its keyboard unplugged while it shows, then plugged in.
        desk.shown();
        desk.open.clear();
        desk.later(20);
        desk.open.insert(KEYBOARD);
        desk.tick();
        assert_eq!(desk.listed(), ["a"]);
        desk.shown();
        assert!(desk.press(KEYBOARD, W));

        // And while it was away.
        desk.open.clear();
        desk.tick();
        desk.hold("a", desk.now);
        desk.tick();
        desk.signals.clear();
        desk.later(20);
        desk.open.insert(KEYBOARD);
        desk.tick();
        assert_eq!(desk.listed(), ["a"]);

        // Under four others.
        let mut desk = Desk::new(vec![
            drawing("1"),
            drawing("2"),
            drawing("3"),
            drawing("4"),
            until_pressed("a"),
        ]);
        desk.tick();
        assert_eq!(desk.listed(), ["1", "2", "3", "4"]);
        desk.signals.remove("a");
        desk.later(20);
        desk.signals.remove("2");
        desk.tick();
        assert_eq!(desk.listed(), ["1", "3", "4", "a"]);
    }

    /// Switched off, deleted, given another trigger, or paused: the wait ends,
    /// and undoing it at once does not bring it back. What else changes leaves
    /// it waiting.
    #[test]
    fn what_ends_a_wait_ends_it_for_good() {
        let changes: [fn(&mut Desk); 5] = [
            |desk| desk.rules[0].enabled = false,
            |desk| desk.rules[0].lasts.until_pressed = false,
            |desk| desk.rules.clear(),
            |desk| {
                // The same receipt answers to it too.
                desk.rules[0].when = resolver::Trigger::Signal {
                    name: "a".into(),
                    equals: "true".into(),
                    hold: false,
                };
            },
            |desk| desk.paused = true,
        ];
        for (i, change) in changes.into_iter().enumerate() {
            let mut desk = Desk::new(vec![until_pressed("a")]);
            desk.tick();
            change(&mut desk);
            desk.tick();
            if i != 1 {
                assert_eq!(desk.listed(), [""; 0], "change {i}");
            }
            desk.rules = vec![until_pressed("a")];
            desk.paused = false;
            desk.tick();
            assert_eq!(desk.listed(), [""; 0], "change {i} undone");
            desk.hold("a", desk.now);
            desk.tick();
            assert_eq!(desk.listed(), ["a"], "the next one, change {i}");
        }

        let mut desk = Desk::new(vec![until_pressed("a")]);
        desk.layout = boards;
        desk.tick();
        desk.signals.clear();
        desk.later(20);
        let space = serde_json::json!({
            "name": "Other",
            "devices": [{ "vid": SECOND.vid, "pid": SECOND.pid }],
            "layer": { "effect": "other", "mask": { "group": "space" }, "params": { "r": 9 } },
        });
        desk.rules = vec![waiting("a", space)];
        desk.open.insert(SECOND);
        desk.tick();
        assert_eq!(desk.listed(), [""; 0]);
        assert_eq!(desk.engine.overlays().of(SECOND).len(), 1);
        desk.shown();
        assert!(!desk.press(SECOND, W));
        assert!(desk.press(SECOND, SPACE));
    }

    /// What came while its rule was off was read by nobody: it waits, as a flash
    /// would show it.
    #[test]
    fn a_rule_switched_on_reads_what_just_came() {
        let mut desk = Desk::new(vec![until_pressed("a")]);
        desk.rules[0].enabled = false;
        desk.tick();
        assert_eq!(desk.listed(), [""; 0]);
        desk.rules[0].enabled = true;
        desk.tick();
        desk.later(20);
        assert_eq!(desk.listed(), ["a"]);
    }

    /// What came during a pause waits if a flash would still show it after.
    #[test]
    fn a_pause_shorter_than_the_seconds_loses_nothing() {
        for (seconds, listed) in [(3, vec!["a"]), (5, vec![])] {
            let mut desk = Desk::new(vec![until_pressed("a")]);
            desk.signals.clear();
            desk.paused = true;
            desk.tick();
            desk.hold("a", desk.now);
            desk.tick();
            desk.later(seconds);
            assert_eq!(desk.listed(), [""; 0]);
            desk.paused = false;
            desk.now -= 1_000;
            desk.tick();
            desk.later(20);
            assert_eq!(desk.listed(), listed, "{seconds} s");
        }
    }

    /// *Resume* ends the wait on its device, shown or hidden, and on it alone;
    /// what is received after it is new, however soon.
    #[test]
    fn resume_ends_the_wait_on_its_device() {
        let mut desk = Desk::new(vec![on_both(until_pressed("a"), SECOND)]);
        desk.layout = boards;
        desk.open.insert(SECOND);
        desk.tick();
        desk.hold("a", desk.now);
        desk.resume();
        assert!(desk.overlays().is_empty());
        desk.tick();
        desk.later(20);
        assert_eq!(desk.listed(), [""; 0]);
        assert_eq!(desk.engine.overlays().of(SECOND).len(), 1);

        // Hidden.
        desk.rules.insert(0, showing("b"));
        desk.hold("b", desk.now);
        desk.hold("a", desk.now);
        desk.tick();
        assert_eq!(desk.listed(), [""; 0]);
        desk.resume();
        desk.signals.remove("b");
        desk.tick();
        assert_eq!(desk.listed(), [""; 0]);

        // Taken after it, in the same millisecond, before the scheduler looks.
        desk.resume();
        desk.hold("a", desk.now);
        desk.tick();
        assert_eq!(desk.listed(), ["a"]);
    }

    /// No key can end it: it lasts its seconds, and for good. One device with a
    /// key is enough, closed or not.
    #[test]
    fn without_a_key_to_press_a_layer_lasts_its_seconds() {
        let over = |desk: &mut Desk| {
            desk.tick();
            assert_eq!(desk.listed(), ["a"]);
            assert!(desk.status().overlays[0].until.is_some());
            desk.shown();
            assert!(!desk.presses.wanted());
            desk.later(5);
            assert_eq!(desk.listed(), [""; 0]);
        };
        let mut desk = Desk::new(vec![until_pressed("a")]);
        desk.keys = false;
        over(&mut desk);

        // The mask covers none at first, the keyboard being another one.
        let mut desk = Desk::new(vec![until_pressed("a")]);
        desk.layout = |_| None;
        desk.tick();
        desk.layout = boards;
        over(&mut desk);

        // The keys come back before the seconds are over. What comes next waits.
        let mut desk = Desk::new(vec![until_pressed("a")]);
        desk.keys = false;
        desk.tick();
        desk.keys = true;
        over(&mut desk);
        desk.hold("a", desk.now);
        desk.tick();
        desk.later(20);
        assert_eq!(desk.listed(), ["a"]);

        let whole = serde_json::json!({ "layer": { "effect": "paints" } });
        let mut desk = Desk::new(vec![Rule {
            devices: vec![LIGHTS],
            ..waiting("a", whole.clone())
        }]);
        desk.layout = boards;
        desk.open.insert(LIGHTS);
        desk.tick();
        desk.shown();
        assert!(!desk.presses.wanted());
        assert_eq!(desk.engine.overlays().of(LIGHTS).len(), 1);
        desk.later(5);
        assert!(desk.engine.overlays().of(LIGHTS).is_empty());

        // Beside a keyboard, unplugged at first.
        let mut desk = Desk::new(vec![on_both(waiting("a", whole), LIGHTS)]);
        desk.layout = boards;
        desk.open = HashSet::from([LIGHTS]);
        desk.tick();
        desk.shown();
        assert!(!desk.presses.wanted(), "no key to read there");
        desk.later(20);
        assert_eq!(desk.engine.overlays().of(LIGHTS).len(), 1);
        desk.open.insert(KEYBOARD);
        desk.tick();
        desk.shown();
        assert!(desk.press(KEYBOARD, W));
        assert!(desk.engine.overlays().of(LIGHTS).is_empty());
    }

    /// *Try* lasts the seconds, a press ends it sooner with the wait of its rule,
    /// and its end leaves that wait alone.
    #[test]
    fn a_try_ends_at_a_press_or_after_its_seconds() {
        let mut desk = Desk::new(vec![until_pressed("a")]);
        desk.signals.clear();
        desk.paused = true;
        desk.try_rule("a");
        desk.tick();
        assert_eq!(desk.listed(), ["a"]);
        desk.shown();
        assert!(desk.press(KEYBOARD, W));
        desk.tick();
        assert_eq!(desk.listed(), [""; 0]);
        desk.try_rule("a");
        desk.tick();
        desk.later(5);
        assert_eq!(desk.listed(), [""; 0], "nobody pressed");

        desk.paused = false;
        desk.hold("a", desk.now);
        desk.tick();
        desk.shown();
        let there = desk.overlays();
        desk.try_rule("a");
        desk.tick();
        desk.later(20);
        assert!(Arc::ptr_eq(&there[0], &desk.overlays()[0]), "started again");
        desk.try_rule("a");
        desk.tick();
        assert!(desk.press(KEYBOARD, W));
        desk.tick();
        assert_eq!(desk.listed(), [""; 0]);

        // Tried again once the key was down.
        desk.try_rule("a");
        desk.tick();
        desk.shown();
        let mark = Mark::now(desk.now);
        desk.now += 1;
        desk.try_rule("a");
        let press = Press {
            at: Instant::now() + crate::runtime::overlays::GRACE,
            scancode: W,
            device: Some((KEYBOARD.vid, KEYBOARD.pid)),
        };
        desk.automations.pressed(&desk.engine, press, mark);
        desk.tick();
        assert_eq!(desk.listed(), ["a"]);

        // A try of any other rule is nobody's key.
        let usual = held(
            "a",
            serde_json::json!({ "layer": { "effect": "paints", "mask": { "group": "wasd" } } }),
        );
        let mut desk = Desk::new(vec![usual]);
        desk.signals.clear();
        desk.try_rule("a");
        desk.tick();
        desk.shown();
        assert!(!desk.presses.wanted());
        assert!(!desk.press(KEYBOARD, W));
        assert_eq!(desk.overlays().len(), 1);
    }

    /// Keys are read while such a layer is in the frames of a device with a key
    /// for it, and none is kept. An effect that reads them goes on.
    #[test]
    fn keys_are_read_while_a_layer_waits_for_one() {
        let mut desk = Desk::new(vec![until_pressed("a")]);
        let press = || Press {
            at: Instant::now(),
            scancode: W,
            device: Some((KEYBOARD.vid, KEYBOARD.pid)),
        };
        desk.tick();
        assert!(!desk.presses.wanted(), "in no frame yet");
        desk.shown();
        assert!(desk.presses.wanted());
        desk.presses.push(press());
        assert_eq!(desk.presses.kept(), 0);

        // Hidden.
        desk.rules.insert(0, showing("b"));
        desk.hold("b", desk.now);
        desk.tick();
        desk.shown();
        assert!(!desk.presses.wanted());
        desk.signals.remove("b");
        desk.tick();
        desk.shown();
        assert!(desk.presses.wanted());

        // Its device gone, without a decision, as when the settings cannot be
        // read.
        desk.automations.leave_keys(&desk.engine);
        assert!(desk.presses.wanted(), "still shown");
        desk.engine.overlays().took(KEYBOARD, 1, &[]);
        desk.automations.leave_keys(&desk.engine);
        assert!(!desk.presses.wanted());
        desk.shown();
        assert!(desk.presses.wanted());

        let effect = desk.presses.read();
        desk.presses.push(press());
        assert_eq!(desk.presses.kept(), 1);
        assert!(desk.press(KEYBOARD, W));
        desk.tick();
        desk.shown();
        assert_eq!(desk.presses.kept(), 1, "taken from the effect");
        desk.presses.push(press());
        assert_eq!(desk.presses.kept(), 2);
        drop(effect);
        assert!(!desk.presses.wanted());
        assert_eq!(desk.presses.kept(), 0);
    }

    /// The list of changes says of such a layer what it says of any other.
    #[test]
    fn a_layer_a_press_ends_is_told_as_any_other() {
        let mut desk = Desk::new(vec![until_pressed("a")]);
        desk.tick();
        desk.overlays()[0].draw();
        assert_eq!(told(&mut desk), [added("paints")]);
        desk.hold("a", desk.now);
        assert_eq!(told(&mut desk), [], "the same layer");
        desk.shown();
        assert!(desk.press(KEYBOARD, W));
        desk.tick();
        let ended = Cause::Rule {
            part: Part::Ended,
            rule: "a".into(),
            name: "a".into(),
            effect: "paints".into(),
            signal: None,
        };
        assert_eq!(desk.told, [(KEYBOARD, removed("paints"), ended)]);
    }

    /// In the rules' order: what is above the first that interrupts is drawn,
    /// what is under it is hidden, and without one all are, the first on top.
    #[test]
    fn an_overlay_draws_over_the_rules_listed_below_it() {
        let layer =
            |id: &str, effect: &str| held(id, serde_json::json!({ "layer": { "effect": effect } }));
        let rules = vec![layer("a", "first"), showing("b"), layer("c", "second")];
        let mut desk = Desk::new(rules);
        assert!(desk.tick().changed);
        assert_eq!(desk.listed(), ["a"]);
        assert_eq!(desk.interrupted_by(), Some("b".into()));
        assert_eq!(
            desk.over_change,
            [0],
            "none came over what was there before"
        );

        desk.signals.remove("b");
        desk.tick();
        assert_eq!(desk.listed(), ["a", "c"]);
        assert_eq!(desk.interrupted_by(), None);
        assert_eq!(desk.acted.last(), Some(&Change::GiveBack));
        assert_eq!(
            desk.over_change,
            [0, 1],
            "\"c\" never over what \"b\" shows"
        );
        // As the engine composes them.
        let effects: Vec<String> = desk.overlays().iter().map(|o| o.effect()).collect();
        assert_eq!(effects, ["first", "second"]);

        // Nothing changed: no effect is read again, and nobody is told.
        assert_eq!(desk.tick(), Ticked::default());
        assert!(desk.read.is_empty());
        // Waiting: nothing runs on the keyboard.
        assert!(desk.status().overlays.iter().all(|o| !o.drawn));
    }

    fn added(effect: &str) -> activity::Change {
        activity::Change::LayerAdded {
            effect: effect.into(),
        }
    }

    fn removed(effect: &str) -> activity::Change {
        activity::Change::LayerRemoved {
            effect: effect.into(),
        }
    }

    /// What a tick adds to the list of changes.
    fn told(desk: &mut Desk) -> Vec<activity::Change> {
        desk.tick();
        desk.told.iter().map(|(_, c, _)| c.clone()).collect()
    }

    /// A rule's layer is told once it is drawn, not while it waits for
    /// something to draw over, and told again when it goes.
    #[test]
    fn a_rules_layer_is_told_as_it_comes_and_goes() {
        let named = serde_json::json!({ "name": "Doorbell", "layer": { "effect": "paints" } });
        let mut desk = Desk::new(vec![held("a", named)]);
        assert_eq!(told(&mut desk), []);
        assert_eq!(told(&mut desk), [], "waiting");
        desk.overlays()[0].draw();
        let rule = |part, signal: Option<&str>| Cause::Rule {
            part,
            rule: "a".into(),
            name: "Doorbell".into(),
            effect: "paints".into(),
            signal: signal.map(Into::into),
        };
        desk.tick();
        let runs = rule(Part::Runs, Some("a"));
        assert_eq!(desk.told, [(KEYBOARD, added("paints"), runs)]);
        assert_eq!(told(&mut desk), [], "nothing changed");

        desk.signals.remove("a");
        desk.tick();
        let ended = rule(Part::Ended, None);
        assert_eq!(desk.told, [(KEYBOARD, removed("paints"), ended.clone())]);
        assert_eq!(told(&mut desk), []);

        // Tried, its signal has nothing to do with it.
        desk.try_rule("a");
        desk.tick();
        desk.overlays()[0].draw();
        desk.tick();
        let tried = rule(Part::Tried, None);
        assert_eq!(desk.told, [(KEYBOARD, added("paints"), tried)]);
    }

    /// Its effect renamed, a layer draws the same: nothing changed.
    #[test]
    fn a_layer_whose_effect_is_renamed_is_not_told() {
        let mut desk = Desk::new(vec![drawing("a")]);
        desk.tick();
        desk.overlays()[0].draw();
        desk.tick();
        desk.engine.rename_everywhere("paints", "other");
        desk.automations
            .tables
            .lock()
            .unwrap()
            .rename("paints", "other");
        desk.rules = vec![held(
            "a",
            serde_json::json!({ "layer": { "effect": "other" } }),
        )];
        let drawing = desk.overlays();
        assert_eq!(told(&mut desk), []);
        assert!(Arc::ptr_eq(&desk.overlays()[0], &drawing[0]), "it goes on");
        assert!(desk.read.is_empty());

        // The rule too goes by the new name, when it has none of its own.
        desk.signals.remove("a");
        desk.tick();
        let ended = Cause::Rule {
            part: Part::Ended,
            rule: "a".into(),
            name: "a".into(),
            effect: "other".into(),
            signal: None,
        };
        assert_eq!(desk.told, [(KEYBOARD, removed("other"), ended)]);
    }

    /// Nor does what a rule shows start again (#481).
    #[test]
    fn an_effect_renamed_while_a_rule_shows_it_goes_on() {
        let shows = |effect: &str| held("a", serde_json::json!({ "show": { "effect": effect } }));
        let mut desk = Desk::new(vec![shows("before")]);
        desk.tick();
        assert_eq!(desk.acted.len(), 1);
        desk.automations
            .tables
            .lock()
            .unwrap()
            .rename("before", "after");
        desk.rules = vec![shows("after")];
        desk.tick();
        assert_eq!(desk.acted.len(), 1, "not taken again");
        assert_eq!(desk.interrupted_by(), Some("a".into()));
    }

    /// A rule tried goes above all of them: the layers it hides are not gone,
    /// even those of the rules listed above it.
    #[test]
    fn a_layer_hidden_by_a_rule_tried_is_not_told_as_gone() {
        let mut desk = Desk::new(vec![drawing("a"), showing("b")]);
        desk.signals.remove("b");
        desk.tick();
        desk.overlays()[0].draw();
        assert_eq!(told(&mut desk), [added("paints")]);

        desk.try_rule("b");
        assert_eq!(told(&mut desk), []);
        assert_eq!(desk.interrupted_by(), Some("b".into()));
    }

    /// Drawn before a rule took the device: told before it.
    #[test]
    fn a_layer_drawn_before_a_change_is_told_before_it() {
        let mut desk = Desk::new(vec![drawing("a"), showing("b")]);
        desk.signals.remove("b");
        desk.tick();
        desk.overlays()[0].draw();
        desk.hold("b", 1_000);
        assert_eq!(told(&mut desk), [added("paints")]);
        assert_eq!(desk.interrupted_by(), Some("b".into()));
        assert_eq!(desk.told_first, 1);
    }

    /// Drawn between two ticks only, as a rule lasting a second: both are told.
    #[test]
    fn a_layer_drawn_for_a_second_is_told() {
        let mut desk = Desk::new(vec![drawing("a")]);
        desk.tick();
        desk.overlays()[0].draw();
        desk.signals.remove("a");
        assert_eq!(told(&mut desk), [added("paints"), removed("paints")]);
    }

    #[test]
    fn a_layer_showing_another_effect_is_told() {
        let mut desk = Desk::new(vec![drawing("a")]);
        desk.tick();
        desk.overlays()[0].draw();
        desk.tick();
        desk.rules = vec![held(
            "a",
            serde_json::json!({ "layer": { "effect": "other" } }),
        )];
        desk.tick();
        desk.overlays()[0].draw();
        let changed = activity::Change::LayerChanged {
            effect: "other".into(),
        };
        assert_eq!(told(&mut desk), [changed]);
    }

    /// Under a rule that interrupts, a layer is hidden: neither gone nor back.
    /// Over by then, it is told once that rule is.
    #[test]
    fn a_layer_hidden_by_another_rule_is_not_told_as_gone() {
        let mut desk = Desk::new(vec![showing("b"), drawing("a")]);
        desk.signals.remove("b");
        desk.tick();
        desk.overlays()[0].draw();
        assert_eq!(told(&mut desk), [added("paints")]);

        desk.hold("b", 1_000);
        assert_eq!(told(&mut desk), []);
        assert_eq!(desk.interrupted_by(), Some("b".into()));
        desk.signals.remove("b");
        assert_eq!(told(&mut desk), []);
        desk.overlays()[0].draw();
        assert_eq!(told(&mut desk), []);

        desk.hold("b", 1_000);
        desk.signals.remove("a");
        assert_eq!(told(&mut desk), []);
        desk.signals.remove("b");
        assert_eq!(told(&mut desk), [removed("paints")]);
    }

    /// One listed above the rule that interrupts goes on its own.
    #[test]
    fn a_layer_over_another_rule_is_told_when_it_goes() {
        let mut desk = Desk::new(vec![drawing("a"), showing("b")]);
        desk.tick();
        desk.overlays()[0].draw();
        desk.tick();
        desk.signals.remove("a");
        assert_eq!(told(&mut desk), [removed("paints")]);
        assert_eq!(desk.interrupted_by(), Some("b".into()));
    }

    /// Someone resumed the device, or unplugged it: no rule ended anything.
    #[test]
    fn a_layer_someone_ended_is_not_told_as_its_rules() {
        let mut desk = Desk::new(vec![drawing("a")]);
        desk.tick();
        desk.overlays()[0].draw();
        desk.tick();
        let ended = desk.automations.end_all(
            &desk.engine,
            KEYBOARD,
            |tables: &Tables| desk.under_way(tables),
            Mark::now(desk.now),
        );
        assert_eq!(ended, ["paints"]);
        assert_eq!(told(&mut desk), []);

        let mut desk = Desk::new(vec![drawing("a")]);
        desk.tick();
        desk.overlays()[0].draw();
        desk.tick();
        desk.open.clear();
        assert_eq!(told(&mut desk), []);
    }

    /// Four at most, and only those that can be drawn take a place: not one that
    /// failed, not one with no light there, and one tried by hand once.
    #[test]
    fn four_overlays_at_most_each_rule_once() {
        let mut desk = Desk::new(["a", "b", "c", "d", "e"].map(drawing).to_vec());
        desk.tick();
        assert_eq!(desk.listed(), ["a", "b", "c", "d"]);

        // One that stops, while it draws or before: the fifth from the next tick.
        desk.overlays()[0].fail();
        assert_eq!(desk.listed(), ["b", "c", "d"]);
        assert!(desk.tick().changed);
        assert_eq!(desk.listed(), ["b", "c", "d", "e"]);
        assert_eq!(desk.read, ["e"], "the one that failed is not started again");

        // One that does not start at all.
        let broken = held("a", serde_json::json!({ "layer": { "effect": "broken" } }));
        let mut desk = Desk::new(vec![
            broken,
            drawing("b"),
            drawing("c"),
            drawing("d"),
            drawing("e"),
        ]);
        desk.tick();
        assert_eq!(desk.listed(), ["b", "c", "d"]);
        desk.tick();
        assert_eq!(desk.listed(), ["b", "c", "d", "e"]);
        desk.tick();
        assert!(desk.read.is_empty(), "tried once");

        // Tried by hand while under way: first, and once.
        let mut desk = Desk::new(["a", "b", "c", "d", "e"].map(drawing).to_vec());
        desk.try_rule("b");
        desk.tick();
        assert_eq!(desk.listed(), ["b", "a", "c", "d"]);

        // A mask with none of the keyboard's lights.
        let mut desk = Desk::new(["a", "b", "c", "d", "e"].map(drawing).to_vec());
        desk.rules[0] = held(
            "a",
            serde_json::json!({ "layer": { "effect": "paints", "mask": { "keys": ["e07f"] } } }),
        );
        desk.tick();
        assert_eq!(desk.listed(), ["b", "c", "d", "e"]);
        assert!(!desk.read.contains(&"a".into()));
    }

    /// *Pause automations* takes them away, but for the one tried by hand.
    #[test]
    fn a_pause_leaves_the_overlay_tried_by_hand() {
        let mut desk = Desk::new(vec![drawing("a"), drawing("b")]);
        desk.tick();
        desk.paused = true;
        desk.try_rule("b");
        desk.tick();
        assert_eq!(desk.listed(), ["b"]);
        desk.paused = false;
        desk.tick();
        assert_eq!(desk.listed(), ["b", "a"]);
    }

    /// An effect that could not be read, or is not compiled yet, is another matter
    /// than one that is broken: it is read again at the next tick, and nothing is said to be
    /// drawn meanwhile.
    #[test]
    fn an_overlay_waits_for_its_effect_to_be_readable() {
        for effect in ["unread", "changed"] {
            let layer = serde_json::json!({ "layer": { "effect": effect } });
            let mut desk = Desk::new(vec![held("a", layer)]);
            for _ in 0..2 {
                assert!(!desk.tick().changed);
                assert_eq!(desk.read, ["a"]);
                assert!(desk.listed().is_empty());
            }
            desk.resume();
            desk.tick();
            assert!(desk.read.is_empty(), "resumed, it waits no more");
        }
    }

    /// Waiting for the disk takes no place: those below are drawn meanwhile, as
    /// many as without it.
    #[test]
    fn an_unread_effect_takes_no_place() {
        let mut rules = vec![held(
            "z",
            serde_json::json!({ "layer": { "effect": "unread" } }),
        )];
        rules.extend(["a", "b", "c", "d", "e"].map(drawing));
        let mut desk = Desk::new(rules);
        desk.tick();
        assert_eq!(desk.listed(), ["a", "b", "c", "d"]);
        assert_eq!(desk.overlays().len(), 4);
    }

    /// Resumed, a run goes on dismissed while another rule's effect hides it: it
    /// does not come back with what it is under when that one ends.
    #[test]
    fn a_resumed_overlay_stays_away_under_an_interruption() {
        let mut rule = drawing("a");
        rule.when = resolver::Trigger::Cron {
            expr: "* * * * * *".into(),
        };
        let mut desk = Desk::new(vec![showing("b"), rule]);
        let shows = desk.signals.remove("b").expect("held");
        desk.tick();
        assert_eq!(desk.listed(), ["a"]);
        desk.resume();
        desk.signals.insert("b".into(), shows);
        for _ in 0..10 {
            desk.now += 1000;
            desk.tick();
        }
        assert_eq!(desk.interrupted_by(), Some("b".into()));
        desk.signals.remove("b");
        desk.now += 1000;
        desk.tick();
        assert_eq!(desk.interrupted_by(), None);
        assert!(desk.listed().is_empty());
    }

    /// Every second for a second is one run, whose end nobody knows. The next
    /// hour, reached with no tick between, as after the computer slept, is
    /// another: its effect starts again and its end is known.
    #[test]
    fn an_overlay_starts_again_with_another_run() {
        let mut rule = drawing("a");
        rule.when = resolver::Trigger::Cron {
            expr: "0 * * * *".into(),
        };
        let mut desk = Desk::new(vec![rule]);
        desk.tick();
        assert_eq!(desk.read, ["a"]);
        assert_eq!(desk.status().overlays[0].until, Some(5_000));

        desk.now = 3_600_000;
        desk.tick();
        assert_eq!(desk.read, ["a"]);
        assert_eq!(desk.status().overlays[0].until, Some(3_605_000));

        desk.rules[0].when = resolver::Trigger::Cron {
            expr: "* * * * * *".into(),
        };
        desk.tick();
        desk.tick();
        assert!(desk.read.is_empty());
        assert_eq!(desk.status().overlays[0].until, None);
    }

    /// A rule corrected on the same held signal is worth another try, and one
    /// left as it was is not.
    #[test]
    fn a_corrected_overlay_is_tried_again() {
        let layer = |effect: &str| held("a", serde_json::json!({ "layer": { "effect": effect } }));
        let mut desk = Desk::new(vec![layer("broken")]);
        desk.tick();
        desk.tick();
        assert!(desk.read.is_empty() && desk.listed().is_empty());

        desk.rules = vec![layer("paints")];
        desk.tick();
        assert_eq!(desk.listed(), ["a"]);
        let handed: Vec<String> = desk.overlays().iter().map(|o| o.effect()).collect();
        assert_eq!(handed, ["paints"]);

        // Another occurrence of a rule that failed is another try.
        desk.rules = vec![layer("broken")];
        desk.tick();
        desk.hold("a", desk.now);
        desk.tick();
        assert_eq!(desk.read, ["a"]);

        // Changed, then back to what failed: its file may have been repaired.
        desk.rules = vec![layer("paints")];
        desk.tick();
        desk.rules = vec![layer("broken")];
        desk.tick();
        assert_eq!(desk.read, ["a"]);
        desk.tick();
        assert!(desk.read.is_empty());
    }

    /// The system's idle count moves by a few milliseconds against the clock:
    /// one stretch without anybody is one occurrence all the same.
    #[test]
    fn a_layer_failing_while_nobody_is_there_is_tried_once() {
        let mut rule = held("a", serde_json::json!({ "layer": { "effect": "broken" } }));
        rule.when = resolver::Trigger::Idle { minutes: 1 };
        let mut desk = Desk::new(vec![rule]);
        // Each tick is a second after the last one.
        let mut reads = |idles: &[i64]| -> usize {
            idles
                .iter()
                .map(|&idle| {
                    desk.idle = Some(idle);
                    desk.tick();
                    desk.read.len()
                })
                .sum()
        };
        assert_eq!(reads(&[60_016, 61_000, 62_015, 62_999]), 1);
        // Somebody came, then nobody for another minute.
        assert_eq!(reads(&[10, 60_010, 61_020]), 1);
    }

    /// Turned from a layer to a `show` and back while its signal is held: it
    /// interrupts, then draws over what the person has.
    #[test]
    fn a_rule_turned_to_the_other_branch_follows_at_the_next_tick() {
        let mut desk = Desk::new(vec![drawing("a")]);
        desk.tick();
        assert_eq!((desk.listed().len(), desk.acted.len()), (1, 0));

        desk.rules = vec![showing("a")];
        desk.tick();
        assert!(desk.listed().is_empty());
        assert_eq!(desk.interrupted_by(), Some("a".into()));

        desk.rules = vec![drawing("a")];
        desk.tick();
        assert_eq!(desk.interrupted_by(), None);
        assert_eq!(desk.acted.last(), Some(&Change::GiveBack));
        assert_eq!(desk.listed(), ["a"]);
    }

    /// Applying an effect, stopping, turning off or splitting ends the rules
    /// that interrupt, those hidden by another included, and leaves the layers.
    /// *Resume* ends both.
    #[test]
    fn a_gesture_leaves_overlays_and_resume_ends_them() {
        let rules = || vec![drawing("over"), showing("first"), showing("second")];
        let mut desk = Desk::new(rules());
        desk.tick();
        assert_eq!(desk.interrupted_by(), Some("first".into()));

        let under_way = desk.under_way(&desk.automations.tables.lock().unwrap());
        {
            let mut tables = desk.automations.tables.lock().unwrap();
            assert!(dismiss_shown(&mut tables, KEYBOARD, under_way));
        }
        desk.tick();
        assert_eq!(desk.interrupted_by(), None, "nor the second");
        assert_eq!(desk.listed(), ["over"]);

        let mut desk = Desk::new(rules());
        desk.tick();
        desk.resume();
        assert!(desk.listed().is_empty(), "at once, not at the next tick");
        assert!(desk.overlays().is_empty());
        desk.tick();
        assert_eq!((desk.listed().len(), desk.interrupted_by()), (0, None));

        // The rules not read: what the engine holds is ended all the same.
        let mut desk = Desk::new(rules());
        desk.tick();
        desk.automations
            .end_all(&desk.engine, KEYBOARD, |_| Vec::new(), Mark::now(desk.now));
        desk.tick();
        assert_eq!(desk.listed().len(), 0);
    }

    /// *Try* is shown on a rule just resumed, whether it interrupts or adds a
    /// layer. The run resumed stays away once the try ends.
    #[test]
    fn a_try_shows_a_rule_just_resumed() {
        let shown = |desk: &Desk| (desk.interrupted_by(), desk.listed());
        for (rule, expected) in [
            (showing("a"), (Some("a".to_string()), vec![])),
            (drawing("a"), (None, vec!["a".to_string()])),
        ] {
            let mut desk = Desk::new(vec![rule]);
            desk.tick();
            assert_eq!(shown(&desk), expected);
            desk.resume();
            desk.tick();
            // What `give_back` does.
            desk.automations.tables.lock().unwrap().running.clear();
            assert_eq!(shown(&desk), (None, vec![]));

            desk.try_rule("a");
            for second in 1..5 {
                desk.tick();
                assert_eq!(shown(&desk), expected, "second {second} of 5");
            }
            desk.tick();
            assert_eq!(shown(&desk), (None, vec![]), "the run stays dismissed");

            // Resumed, the try ends too, and another one is shown.
            desk.try_rule("a");
            desk.tick();
            assert_eq!(shown(&desk), expected);
            desk.resume();
            desk.automations.tables.lock().unwrap().running.clear();
            desk.tick();
            assert_eq!(shown(&desk), (None, vec![]), "the try stays dismissed");
            desk.try_rule("a");
            desk.tick();
            assert_eq!(shown(&desk), expected);
        }
    }

    /// *Resume* on a try does not reach the rule's next occurrence: every ten
    /// seconds for two, the one after the try is shown.
    #[test]
    fn resuming_a_try_leaves_the_next_occurrence() {
        let mut rule = drawing("a");
        rule.when = resolver::Trigger::Cron {
            expr: "*/10 * * * * *".into(),
        };
        let mut desk = Desk::new(vec![rule]);
        desk.now = 9_000;
        desk.tick();
        assert_eq!(desk.listed(), ["a"], "at 10 s");
        desk.resume();
        desk.now = 16_000;
        desk.try_rule("a");
        desk.tick();
        assert_eq!(desk.listed(), ["a"], "tried, to 21 s");
        desk.resume();
        desk.tick();
        assert!(desk.listed().is_empty(), "at 18 s");
        desk.now = 19_000;
        desk.tick();
        assert_eq!(desk.listed(), ["a"], "at 20 s");
    }

    /// The same for a try that is over and still on screen, until the next tick.
    #[test]
    fn resuming_a_try_just_over_leaves_the_next_occurrence() {
        let mut rule = showing("a");
        rule.when = resolver::Trigger::Cron {
            expr: "0 * * * * *".into(),
        };
        let mut desk = Desk::new(vec![rule]);
        desk.now = 53_600;
        desk.tick();
        assert_eq!(desk.interrupted_by(), None);
        desk.try_rule("a");
        desk.tick();
        assert_eq!(desk.interrupted_by(), Some("a".into()), "to 59.6 s");
        desk.now = 59_800;
        desk.resume();
        desk.tick();
        assert_eq!(desk.interrupted_by(), Some("a".into()), "at 60.8 s");
    }

    /// *Resume* ends the run as the rule is now: shortened from a minute to ten
    /// seconds while it was shown, it comes back at its next time.
    #[test]
    fn resuming_a_shortened_rule_leaves_its_next_occurrence() {
        let lasting = |seconds: u32| {
            let mut rule = held(
                "a",
                serde_json::json!({
                    "show": { "effect": "paints" }, "for": { "seconds": seconds },
                }),
            );
            rule.when = resolver::Trigger::Cron {
                expr: "*/20 * * * * *".into(),
            };
            rule
        };
        let mut desk = Desk::new(vec![lasting(60)]);
        desk.now = 60_000;
        desk.tick();
        assert_eq!(desk.interrupted_by(), Some("a".into()));
        desk.rules = vec![lasting(10)];
        desk.resume();
        desk.tick();
        assert_eq!(desk.interrupted_by(), None, "at 62 s");
        desk.now = 79_500;
        desk.tick();
        assert_eq!(desk.interrupted_by(), Some("a".into()), "at 80.5 s");
    }

    /// [`showing`], another effect.
    fn showing_other(id: &str) -> Rule {
        held(id, serde_json::json!({ "show": { "effect": "other" } }))
    }

    /// A rule changed while its effect interrupts the device shows the new one
    /// at the next tick, once, and still gives the device back at its end.
    #[test]
    fn a_rule_changed_while_shown_shows_what_it_is_now() {
        let mut desk = Desk::new(vec![showing("a")]);
        desk.tick();
        desk.tick();
        assert_eq!(desk.changes(), 1, "unchanged, it goes on");

        desk.rules = vec![showing_other("a")];
        assert!(desk.tick().changed);
        desk.tick();
        assert_eq!(desk.changes(), 2);
        assert_eq!(desk.status().interruption.unwrap().effect, "other");

        let mut settings = showing_other("a");
        let show = settings.show.as_mut().unwrap();
        show.params.insert("r".into(), 255.into());
        desk.rules = vec![settings];
        desk.tick();
        assert_eq!(desk.changes(), 3, "another setting of the same effect");

        desk.rules[0].name = "renamed".into();
        assert!(desk.tick().changed);
        assert_eq!(desk.status().interruption.unwrap().name, "renamed");
        assert_eq!(desk.changes(), 3, "its name is not what it shows");

        desk.signals.clear();
        desk.tick();
        assert_eq!(desk.acted.last(), Some(&Change::GiveBack));
    }

    /// A rule turned, while shown, from *as long as its signal holds* to five
    /// seconds from each receipt says when it ends from then on.
    #[test]
    fn a_rule_given_an_end_while_shown_says_it() {
        let mut desk = Desk::new(vec![showing("a")]);
        desk.tick();
        desk.signals.get_mut("a").unwrap().received = 2_500;
        let when = serde_json::json!({
            "kind": "signal", "name": "a", "equals": "", "hold": false
        });
        let show = serde_json::json!({ "show": { "effect": "paints" }, "when": when });
        desk.rules = vec![held("a", show)];
        assert!(desk.tick().changed);
        assert_eq!(desk.status().interruption.unwrap().until, Some(7_500));
        assert_eq!(desk.changes(), 1);

        // A layer too.
        let mut desk = Desk::new(vec![drawing("a")]);
        desk.tick();
        let drawn = desk.overlays();
        desk.signals.get_mut("a").unwrap().received = 1_500;
        desk.rules[0].when = serde_json::from_value(when).unwrap();
        assert!(desk.tick().changed);
        assert_eq!(desk.status().overlays[0].until, Some(6_500));
        assert!(Arc::ptr_eq(&drawn[0], &desk.overlays()[0]));
    }

    /// A try during the rule's own run, then that run again: the effect goes on,
    /// and the end shown is that of the one on screen, which the window hears of.
    #[test]
    fn a_try_and_the_run_it_is_made_during_each_say_their_end() {
        let mut desk = Desk::new(vec![showing("a")]);
        desk.tick();
        let until = |desk: &Desk| desk.status().interruption.unwrap().until;
        assert_eq!(until(&desk), None, "while its signal is held");
        assert!(!desk.tick().changed, "nothing to tell while it lasts");

        desk.try_rule("a");
        assert!(desk.tick().changed);
        assert_eq!(until(&desk), Some(8_000), "five seconds from 3 s");
        assert!(!desk.tick().changed);

        desk.try_rule("a");
        assert!(desk.tick().changed);
        assert_eq!(until(&desk), Some(10_000), "tried again at 5 s");

        desk.now = 9_500;
        assert!(desk.tick().changed);
        assert_eq!(until(&desk), None, "the try is over");
        assert_eq!(desk.changes(), 1);

        // A layer says the same.
        let mut desk = Desk::new(vec![drawing("a")]);
        for end in [6_000, 7_000] {
            desk.try_rule("a");
            desk.tick();
            assert_eq!(desk.status().overlays[0].until, Some(end));
        }
    }

    /// Every fifteen seconds for fifteen: one run, with no end announced once it
    /// goes on, until a change to the rule moves it. After a try, the occurrence
    /// it comes back to has one. The window hears of each, and nothing restarts,
    /// a layer included.
    #[test]
    fn a_rule_by_the_clock_says_its_end_as_it_is_now() {
        for (kind, changes) in [("show", 1), ("layer", 0)] {
            let lasting = |seconds: u32| {
                let mut rule = held(
                    "a",
                    serde_json::json!({
                        kind: { "effect": "paints" }, "for": { "seconds": seconds },
                    }),
                );
                rule.when = resolver::Trigger::Cron {
                    expr: "*/15 * * * * *".into(),
                };
                rule
            };
            let mut desk = Desk::new(vec![lasting(15)]);
            let mut told = None;
            let mut until_at = |desk: &mut Desk, now: i64| {
                desk.now = now - 1_000;
                let changed = desk.tick().changed;
                let status = desk.status();
                let until = match status.interruption {
                    Some(interruption) => interruption.until,
                    None => status.overlays[0].until,
                };
                assert_eq!(changed, told != Some(until), "{kind} at {now}");
                told = Some(until);
                until
            };
            assert_eq!(until_at(&mut desk, 60_000), Some(75_000), "{kind}");
            let drawn = desk.overlays();
            assert_eq!(until_at(&mut desk, 75_000), None, "{kind}");
            assert_eq!(until_at(&mut desk, 76_000), None, "{kind}");
            desk.rules = vec![lasting(10)];
            assert_eq!(until_at(&mut desk, 77_000), Some(85_000), "{kind}");
            desk.rules = vec![lasting(15)];
            assert_eq!(until_at(&mut desk, 78_000), Some(90_000), "{kind}");
            assert_eq!(until_at(&mut desk, 90_000), None, "{kind}");
            desk.rules = vec![lasting(20)];
            assert_eq!(until_at(&mut desk, 91_000), Some(110_000), "{kind}");
            desk.rules = vec![lasting(15)];
            assert_eq!(until_at(&mut desk, 92_000), Some(105_000), "{kind}");
            desk.try_rule("a");
            assert_eq!(until_at(&mut desk, 93_000), Some(107_000), "{kind}");
            assert_eq!(until_at(&mut desk, 107_000), Some(120_000), "{kind}");
            assert_eq!(desk.changes(), changes, "{kind}");
            assert_eq!(desk.overlays().len(), drawn.len(), "{kind}");
            for (before, after) in drawn.iter().zip(desk.overlays()) {
                assert!(Arc::ptr_eq(before, &after));
            }
        }
    }

    /// *Resume* while a rule is both under way and tried ends the two.
    #[test]
    fn resuming_ends_a_try_and_the_run_under_it() {
        let mut desk = Desk::new(vec![showing("a")]);
        desk.tick();
        desk.try_rule("a");
        desk.tick();
        assert_eq!(desk.interrupted_by(), Some("a".into()));
        desk.resume();
        for _ in 0..8 {
            desk.tick();
            assert_eq!(desk.interrupted_by(), None);
        }
    }

    /// A tick that read the rules before *Resume*, and hands its list over
    /// after: nothing of it is taken, and the next tick knows.
    #[test]
    fn a_list_computed_before_resume_is_not_drawn() {
        let mut desk = Desk::new(vec![drawing("a"), showing("b")]);
        let under_way = desk.under_way(&desk.automations.tables.lock().unwrap());
        let epoch = desk.engine.overlays().epoch();
        let ticked = desk.tick_from(epoch, |automations, engine| {
            automations.end_all(engine, KEYBOARD, |_| under_way.clone(), Mark::now(0));
        });
        assert!(ticked.late);
        assert!(desk.overlays().is_empty());
        assert!(desk.listed().is_empty());
        assert!(desk.acted.is_empty(), "nor does what it decided interrupt");

        assert!(!desk.tick().late);
        assert!(desk.overlays().is_empty());
        assert_eq!(desk.interrupted_by(), None);
    }

    /// A gap ends a run and starts the next; an end is said while it is known.
    #[test]
    fn an_overlay_says_when_it_ends() {
        let mut flash = drawing("a");
        flash.when = resolver::Trigger::Signal {
            name: "a".into(),
            equals: String::new(),
            hold: false,
        };
        let mut desk = Desk::new(vec![flash]);
        desk.hold("a", 1_500);
        desk.tick();
        assert_eq!(desk.status().overlays[0].until, Some(6_500));
        let first = desk.overlays();
        // Received again before the end: one run, whose end nobody knows.
        desk.hold("a", 2_500);
        desk.tick();
        assert_eq!(desk.status().overlays[0].until, None);
        assert!(Arc::ptr_eq(&first[0], &desk.overlays()[0]));
    }

    /// A layer that cannot draw is refused when it is new, and kept when it was
    /// already in the file, so that another rule can be edited.
    #[test]
    fn a_broken_layer_is_refused_when_it_is_new() {
        let good = |id: &str| {
            serde_json::json!({
                "id": id, "enabled": true,
                "devices": [{ "vid": KEYBOARD.vid, "pid": KEYBOARD.pid }],
                "when": { "kind": "idle", "minutes": 10 },
                "layer": { "effect": "shipped:Clock" }
            })
        };
        let mut broken = good("broken");
        broken["layer"]["opacity"] = 101.into();
        let file = [good("a"), broken.clone()];

        assert!(check_rules(&[good("a"), good("b")], &file).is_ok());
        assert!(check_rules(&[good("edited"), broken.clone()], &file).is_ok());
        let refused = check_rules(&[good("a"), broken.clone()], &[good("a")]).unwrap_err();
        assert!(refused.to_string().contains("0 to 100"), "{refused}");
        broken["layer"]["opacity"] = 102.into();
        assert!(check_rules(&[broken], &file).is_err());
    }

    /// So is a program Windows could not name, which the refusal does not repeat.
    #[test]
    fn a_program_no_file_can_name_is_refused_when_it_is_new() {
        let waits = |name: &str| {
            serde_json::json!({
                "id": "a", "name": "Mine", "enabled": true,
                "devices": [{ "vid": KEYBOARD.vid, "pid": KEYBOARD.pid }],
                "when": { "kind": "app", "name": name },
                "show": { "effect": "shipped:Clock" }
            })
        };
        assert!(check_rules(&[waits("Zebra.exe")], &[]).is_ok());
        assert!(check_rules(&[waits(&"é".repeat(255))], &[]).is_ok());
        for name in ["", "Zebra?.exe", &"Zebra".repeat(52)] {
            let refused = check_rules(&[waits(name)], &[]).unwrap_err().to_string();
            assert!(refused.contains("Mine"), "{refused}");
            assert!(!refused.contains("ebra"), "{refused}");
            assert!(check_rules(&[waits(name)], &[waits(name)]).is_ok());
        }
    }

    /// Nothing, then a rule: interrupt. Another rule: interrupt again. No rule:
    /// give back.
    #[test]
    fn a_tick_changes_a_device_when_the_rule_does() {
        assert_eq!(decide(None, None), None);
        assert_eq!(
            decide(None, Some(occurrence("hourly", 0, 10_000))),
            Some(Change::Interrupt(Box::new(occurrence("hourly", 0, 10_000))))
        );
        assert!(matches!(
            decide(
                Some(&mut running("hourly", 0, 10_000)),
                Some(occurrence("night", 0, 20_000))
            ),
            Some(Change::Interrupt(_))
        ));
        assert_eq!(
            decide(Some(&mut running("hourly", 0, 10_000)), None),
            Some(Change::GiveBack)
        );
    }

    /// Every second for a second: each occurrence continues the run, nothing
    /// restarts, and the run's end is no longer announced.
    #[test]
    fn touching_occurrences_are_one_run() {
        let mut current = running("steady", 0, 1_000);
        assert_eq!(
            decide(Some(&mut current), Some(occurrence("steady", 1_000, 2_000))),
            None
        );
        assert_eq!(current.interruption.until, 2_000);
        assert!(current.continued);
        assert_eq!(current.status().until, None);

        // An hour later is a new run, and starts again.
        assert!(matches!(
            decide(
                Some(&mut running("hourly", 0, 10_000)),
                Some(occurrence("hourly", 3_600_000, 3_610_000))
            ),
            Some(Change::Interrupt(_))
        ));
    }

    /// A layer flashed for five seconds says when it ends, at each look, until
    /// another receipt continues it.
    #[test]
    fn a_layer_says_when_it_ends_until_it_is_continued() {
        let when = serde_json::json!({
            "kind": "signal", "name": "flash", "equals": "", "hold": false
        });
        let layer = serde_json::json!({ "layer": { "effect": "paints" }, "when": when });
        let mut desk = Desk::new(vec![held("flash", layer)]);
        let until = |desk: &mut Desk| {
            desk.tick();
            desk.status().overlays[0].until
        };
        assert_eq!(until(&mut desk), Some(6_000));
        assert_eq!(until(&mut desk), Some(6_000), "the same receipt");
        desk.hold("flash", 3_500);
        assert_eq!(until(&mut desk), None, "how long is not known any more");
    }

    /// One that stops while the list is made is not read again for the same
    /// occurrence.
    #[test]
    fn a_layer_stopping_while_the_list_is_made_is_not_started_again() {
        let mut desk = Desk::new(vec![drawing("late"), drawing("stops")]);
        desk.signals.remove("late");
        desk.tick();
        assert_eq!(desk.listed(), ["stops"]);
        desk.hold("late", desk.now);
        let epoch = desk.engine.overlays().epoch();
        desk.tick_from(epoch, |_, engine| {
            engine.overlays().of(KEYBOARD)[0].fail();
        });
        assert_eq!(desk.read, ["late"]);
        assert_eq!(desk.listed(), ["late"]);
    }

    /// Nobody at the computer: each look finds the same stretch, known a second
    /// ahead. It is one run, never restarted, and the card announces no end.
    #[test]
    fn an_idle_stretch_is_one_run_with_no_end_announced() {
        let idle = |until| Occurrence {
            open: true,
            ..occurrence("away", 0, until)
        };
        let mut current = Running {
            interruption: idle(1_000),
            ..running("away", 0, 1_000)
        };
        assert_eq!(current.status().until, None, "open from the start");
        assert_eq!(decide(Some(&mut current), Some(idle(2_000))), None);
        assert_eq!(current.interruption.until, 2_000);
    }

    /// Resume on a run of back-to-back occurrences holds while they keep coming,
    /// and gives way to a rule that starts meanwhile.
    #[test]
    fn a_dismissed_run_stays_dismissed_while_it_continues() {
        let mut dismissed = HashMap::from([(run("steady"), 1_000)]);

        let answer = interrupting(
            vec![
                occurrence("steady", 1_000, 2_000),
                occurrence("rain", 1_000, 30_000),
            ],
            &mut dismissed,
        );
        assert_eq!(answer, Some("rain".into()));
        assert_eq!(dismissed[&run("steady")], 2_000, "pushed on");

        // After a gap, the rule comes back, and its dismissal is gone.
        let answer = interrupting(vec![occurrence("steady", 60_000, 61_000)], &mut dismissed);
        assert_eq!(answer, Some("steady".into()));
        assert!(dismissed.is_empty());
    }

    /// Resume on the hourly clock dismisses this hour, not the next.
    #[test]
    fn a_dismissed_hour_comes_back_the_next_hour() {
        let mut dismissed = HashMap::from([(run("hourly"), 10_000)]);
        assert!(interrupting(vec![occurrence("hourly", 0, 10_000)], &mut dismissed).is_none());
        assert!(interrupting(
            vec![occurrence("hourly", 3_600_000, 3_610_000)],
            &mut dismissed
        )
        .is_some());
    }

    /// Acting on the keyboard while the hourly clock hides the night ends both:
    /// the night does not take the keyboard back a second later. The next hour
    /// still comes, and so does the next night.
    #[test]
    fn a_gesture_ends_every_rule_under_way() {
        const HOUR: i64 = 3_600_000;
        let hourly = |hour: i64| occurrence("hourly", hour * HOUR, hour * HOUR + 10_000);
        let night = |day: i64| occurrence("night", day * DAY_MS, day * DAY_MS + 9 * HOUR);
        let mut tables = Tables::default();
        tables
            .running
            .insert(KEYBOARD, running("hourly", HOUR, HOUR + 10_000));

        assert!(dismiss_runs(
            &mut tables,
            KEYBOARD,
            vec![hourly(1), night(0)],
        ));
        let dismissed = &mut tables.dismissed;
        assert!(interrupting(vec![hourly(1), night(0)], dismissed).is_none());
        assert!(
            interrupting(vec![night(0)], dismissed).is_none(),
            "the night stays dismissed once the hour ends"
        );
        assert_eq!(
            interrupting(vec![hourly(2), night(0)], dismissed),
            Some("hourly".into()),
            "the next hour"
        );
        assert_eq!(
            interrupting(vec![night(1)], dismissed),
            Some("night".into()),
            "the next night"
        );
    }

    /// A hidden run of back-to-back occurrences is dismissed as a run: the
    /// occurrence after the gesture continues it and stays dismissed.
    #[test]
    fn a_gesture_ends_a_hidden_run_as_a_run() {
        let mut tables = Tables::default();
        tables
            .running
            .insert(KEYBOARD, running("hourly", 0, 10_000));
        dismiss_runs(
            &mut tables,
            KEYBOARD,
            vec![
                occurrence("hourly", 0, 10_000),
                occurrence("steady", 5_000, 6_000),
            ],
        );
        assert!(interrupting(
            vec![occurrence("steady", 6_000, 7_000)],
            &mut tables.dismissed
        )
        .is_none());
    }

    /// A rule for a program in front, which takes the lighting.
    fn in_front(id: &str, program: &str) -> Rule {
        let branch = serde_json::json!({
            "when": { "kind": "app", "name": program },
            "show": { "effect": "paints" }
        });
        held(id, branch)
    }

    /// What each tick shows on the keyboard, `front` in front from the first one.
    fn seen(desk: &mut Desk, front: Option<&'static str>, ticks: usize) -> Vec<Option<String>> {
        desk.front = front;
        (0..ticks)
            .map(|_| {
                desk.tick();
                desk.interrupted_by()
            })
            .collect()
    }

    /// It takes the lighting a second after its program came in front, and gives
    /// it back a second after that one left. Another rule's program takes it from
    /// the first, with nothing between; a shorter passage changes nothing, and an
    /// effect that stays never restarts.
    #[test]
    fn a_rule_follows_the_application_in_front() {
        let on = |id: &str| Some(id.to_owned());
        let mut desk = Desk::new(vec![
            in_front("code", "Code.exe"),
            in_front("game", "game.exe"),
        ]);
        assert_eq!(seen(&mut desk, None, 2), [None, None]);
        assert_eq!(
            seen(&mut desk, Some("CODE.EXE"), 3),
            [None, on("code"), on("code")]
        );
        assert_eq!(desk.status().interruption.unwrap().until, None, "no end");
        assert_eq!(seen(&mut desk, Some("candeo.exe"), 1), [on("code")]);
        assert_eq!(
            seen(&mut desk, Some("Code.exe"), 2),
            [on("code"), on("code")]
        );
        assert_eq!(seen(&mut desk, None, 1), [on("code")]);
        assert_eq!(
            seen(&mut desk, Some("Game.exe"), 2),
            [on("code"), on("game")]
        );
        assert_eq!(
            seen(&mut desk, Some("VSCode.exe"), 3),
            [on("game"), None, None]
        );
        let changes: Vec<&str> = desk
            .acted
            .iter()
            .map(|change| match change {
                Change::Interrupt(o) => o.rule.as_str(),
                Change::GiveBack => "back",
            })
            .collect();
        assert_eq!(changes, ["code", "game", "back"]);
    }

    /// A layer follows it too, and *Try* shows a rule whatever is in front.
    #[test]
    fn a_layer_follows_the_application_in_front() {
        let layer = serde_json::json!({
            "when": { "kind": "app", "name": "Code.exe" },
            "layer": { "effect": "paints" }
        });
        let mut desk = Desk::new(vec![held("a", layer)]);
        desk.front = Some("Code.exe");
        desk.tick();
        assert_eq!(desk.listed(), [""; 0]);
        desk.tick();
        assert_eq!(desk.listed(), ["a"]);
        desk.front = None;
        desk.tick();
        desk.tick();
        assert_eq!(desk.listed(), [""; 0]);

        desk.try_rule("a");
        desk.tick();
        assert_eq!(desk.listed(), ["a"]);
        desk.later(5);
        assert_eq!(desk.listed(), [""; 0]);
    }

    /// The second counts from the reading, not from the start of a decision that
    /// waited for a device before it.
    #[test]
    fn a_second_in_front_is_between_two_readings() {
        let mut desk = Desk::new(vec![in_front("code", "Code.exe")]);
        desk.read_after = 250;
        assert_eq!(seen(&mut desk, Some("Code.exe"), 1), [None]);
        desk.read_after = 0;
        assert_eq!(
            seen(&mut desk, Some("Code.exe"), 2),
            [None, Some("code".into())]
        );
    }

    /// The computer's clock set back during a visit restarts nothing.
    #[test]
    fn a_visit_goes_on_when_the_clock_is_set_back() {
        let layer = serde_json::json!({
            "when": { "kind": "app", "name": "Code.exe" },
            "layer": { "effect": "paints" }
        });
        let mut desk = Desk::new(vec![held("over", layer), in_front("code", "Code.exe")]);
        seen(&mut desk, Some("Code.exe"), 2);
        let drawn = desk.overlays();
        assert_eq!((desk.listed(), desk.acted.len()), (vec!["over".into()], 1));
        desk.now -= 3_600_000;
        assert_eq!(
            seen(&mut desk, Some("Code.exe"), 3),
            [
                Some("code".into()),
                Some("code".into()),
                Some("code".into())
            ]
        );
        assert_eq!(desk.acted.len(), 1);
        assert!(Arc::ptr_eq(&drawn[0], &desk.overlays()[0]));
    }

    /// *Resume* and applying an effect end the visit, however long it lasts and
    /// whatever the clock says; the next one, however soon, is another.
    #[test]
    fn a_gesture_ends_the_visit_to_an_application() {
        let mut desk = Desk::new(vec![in_front("code", "Code.exe")]);
        seen(&mut desk, Some("Code.exe"), 2);
        // The computer's clock set back an hour: it is the same visit.
        desk.now -= 3_600_000;
        desk.resume();
        desk.automations.tables.lock().unwrap().running.clear();
        assert_eq!(seen(&mut desk, Some("Code.exe"), 2), [None, None]);
        // The scheduler decided nothing for a while, then for two days.
        desk.later(120);
        assert_eq!(desk.interrupted_by(), None);
        desk.later(2 * 86_400);
        assert_eq!(desk.interrupted_by(), None);
        assert_eq!(seen(&mut desk, Some("CODE.EXE"), 2), [None, None]);

        assert_eq!(seen(&mut desk, Some("other.exe"), 2), [None, None]);
        assert_eq!(
            seen(&mut desk, Some("Code.exe"), 2),
            [None, Some("code".into())]
        );
        assert_eq!(desk.automations.tables.lock().unwrap().dismissed.len(), 0);

        // By hand, over a layer that stays.
        let layer = serde_json::json!({
            "when": { "kind": "app", "name": "Code.exe" },
            "layer": { "effect": "paints" }
        });
        desk.rules.insert(0, held("over", layer));
        desk.tick();
        let under_way = desk.under_way(&desk.automations.tables.lock().unwrap());
        {
            let mut tables = desk.automations.tables.lock().unwrap();
            assert!(dismiss_shown(&mut tables, KEYBOARD, under_way));
            tables.running.clear();
        }
        desk.tick();
        assert_eq!(desk.interrupted_by(), None);
        assert_eq!(desk.listed(), ["over"]);
    }

    /// A decision that settles another application comes before *Resume* or after
    /// it: what it ends is what is settled as it ends it.
    #[test]
    fn resume_ends_the_visit_settled_as_it_acts() {
        let mut desk = Desk::new(vec![
            in_front("code", "Code.exe"),
            in_front("game", "game.exe"),
        ]);
        assert_eq!(
            seen(&mut desk, Some("Code.exe"), 2),
            [None, Some("code".into())]
        );
        desk.step = 500;
        desk.front = Some("game.exe");
        desk.tick();
        desk.automations.end_all(
            &desk.engine,
            KEYBOARD,
            |tables| desk.under_way(tables),
            Mark::now(desk.now),
        );
        desk.automations.tables.lock().unwrap().running.clear();
        assert_eq!(
            seen(&mut desk, Some("game.exe"), 2),
            [None, Some("game".into())],
            "one ended, the other settled after"
        );
    }

    /// Nothing is read in front unless a rule that can run waits for an
    /// application; what was is then forgotten.
    #[test]
    fn what_is_in_front_is_read_for_a_rule_that_waits_for_it() {
        let mut desk = Desk::new(vec![showing("b")]);
        desk.front = Some("Code.exe");
        desk.signals.clear();
        desk.tick();
        assert_eq!(desk.looks.get(), 0, "no such rule");
        desk.rules = vec![Rule {
            enabled: false,
            ..in_front("code", "Code.exe")
        }];
        desk.tick();
        assert_eq!(desk.looks.get(), 0, "switched off");
        desk.rules = vec![Rule {
            devices: Vec::new(),
            ..in_front("code", "Code.exe")
        }];
        desk.tick();
        assert_eq!(desk.looks.get(), 0, "one that does nothing");
        desk.rules = vec![in_front("code", "Code.exe")];
        desk.paused = true;
        desk.tick();
        assert_eq!(desk.looks.get(), 0, "paused");
        desk.paused = false;
        desk.tick();
        desk.tick();
        assert_eq!(desk.looks.get(), 2, "once a tick");
        assert_eq!(desk.interrupted_by(), Some("code".into()));

        desk.paused = true;
        desk.tick();
        assert_eq!(desk.interrupted_by(), None);
        desk.paused = false;
        desk.tick();
        assert_eq!(desk.interrupted_by(), None, "it settles again");
        desk.paused = true;
        desk.tick();
        desk.paused = false;
        desk.tick();
        assert_eq!(desk.interrupted_by(), None, "from the start");
        desk.tick();
        assert_eq!(desk.interrupted_by(), Some("code".into()));
    }

    /// The effect of a rule cannot be prepared: the lighting of the application
    /// before goes at the next decision, or one later for each more.
    #[test]
    fn a_rule_that_cannot_start_keeps_the_one_before_a_second() {
        let broken = |id: &str| {
            let mut rule = in_front(id, "game.exe");
            rule.show.as_mut().unwrap().effect = "broken".into();
            rule
        };
        let on = Some("code".to_owned());
        let mut desk = Desk::new(vec![in_front("code", "Code.exe"), broken("one")]);
        seen(&mut desk, Some("Code.exe"), 2);
        assert_eq!(
            seen(&mut desk, Some("game.exe"), 3),
            [on.clone(), on.clone(), None]
        );
        let mut desk = Desk::new(vec![
            in_front("code", "Code.exe"),
            broken("one"),
            broken("two"),
        ]);
        seen(&mut desk, Some("Code.exe"), 2);
        assert_eq!(
            seen(&mut desk, Some("game.exe"), 4),
            [on.clone(), on.clone(), on, None]
        );
    }

    /// Back while the applications between could show nothing: it is another
    /// visit, which starts its effect again.
    #[test]
    fn the_next_visit_starts_its_effect_again() {
        let broken = |id: &str| {
            let mut rule = in_front(id, "game.exe");
            rule.show.as_mut().unwrap().effect = "broken".into();
            rule
        };
        let on = Some("code".to_owned());
        let mut desk = Desk::new(vec![
            in_front("code", "Code.exe"),
            broken("one"),
            broken("two"),
            broken("three"),
        ]);
        desk.step = 500;
        assert_eq!(
            seen(&mut desk, Some("Code.exe"), 3),
            [None, None, on.clone()]
        );
        assert_eq!(
            seen(&mut desk, Some("game.exe"), 3),
            [on.clone(), on.clone(), on.clone()]
        );
        assert_eq!(
            seen(&mut desk, Some("Code.exe"), 2),
            [on.clone(), on.clone()]
        );
        assert_eq!(desk.acted.len(), 1);
        assert_eq!(seen(&mut desk, Some("Code.exe"), 1), [on]);
        assert_eq!(desk.acted.len(), 2);
    }

    /// The scheduler looks again as an application settles, not at the next
    /// second of the clock; a look it missed does not make it spin.
    #[test]
    fn the_scheduler_wakes_as_an_application_settles() {
        let at = Instant::now();
        let after = |ms| Some(at + Duration::from_millis(ms));
        assert_eq!(
            until_next_look(10_300, None, at),
            Duration::from_millis(705)
        );
        assert_eq!(
            until_next_look(10_300, after(200), at),
            Duration::from_millis(200)
        );
        assert_eq!(
            until_next_look(10_300, after(900), at),
            Duration::from_millis(705)
        );
        assert_eq!(
            until_next_look(10_300, Some(at), at),
            Duration::from_millis(705)
        );
        let missed = at.checked_sub(Duration::from_millis(5));
        assert_eq!(
            until_next_look(10_300, missed, at),
            Duration::from_millis(705)
        );
    }

    /// Past the second means just past it: a tick never lands before the second
    /// it is about.
    #[test]
    fn the_scheduler_wakes_just_past_the_next_second() {
        assert_eq!(until_next_second(10_000), Duration::from_millis(1005));
        assert_eq!(until_next_second(10_999), Duration::from_millis(6));
    }

    /// A rule's effect is a firmware one, or a loop to run — and the scheduler
    /// tells them apart by the id alone. What a firmware id means is the
    /// device's business, not this module's.
    #[test]
    fn hardware_ids_name_firmware_effects() {
        assert_eq!(hardware("hardware:off"), Some("hardware:off"));
        assert_eq!(
            hardware("hardware:spectrumCycle"),
            Some("hardware:spectrumCycle")
        );
        assert_eq!(hardware("hardware:m18-0f"), Some("hardware:m18-0f"));
        assert_eq!(hardware("shipped:Clock"), None);
    }
}
