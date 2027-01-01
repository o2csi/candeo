//! What changed the lighting, and why (#427): the last changes of every device,
//! which the window lists under the rules.
//!
//! Held in memory and nowhere else: it answers "why is my keyboard showing
//! this", now, and is forgotten when Candeo quits. A bug report has the log.
//!
//! A line is a change someone or a rule made, not a frame: neither a slider
//! being moved, nor a setting or a brightness following a signal, nor a preview.

use std::collections::VecDeque;
use std::sync::Mutex;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{AppState, DeviceRef};

/// How many changes are kept: a day of a rule on the hour, start and end.
const KEPT: usize = 100;

/// How long after an effect stopped another one is what replaced it: the window
/// stops the loop before it asks for a firmware effect, one gesture in two
/// commands.
const REPLACED_WITHIN_MS: i64 = 2_000;

/// Emitted when a change is added; `ACTIVITY_CHANGED` in `src/api/candeo.ts`.
const CHANGED: &str = "candeo://activity-changed";

/// One line of the list.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Line {
    /// Tells a line apart from the others, for as long as Candeo runs.
    pub id: u64,
    /// When, in epoch milliseconds.
    pub at: i64,
    /// The device's name, as everywhere in the window; never its serial.
    pub device: String,
    /// The region's name as its definition writes it, when one alone changed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<candeo_device::Text>,
    pub change: Change,
    pub cause: Cause,
}

/// What changed. Effects are named by their key.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Change {
    /// This effect now runs, *Off* included.
    Effect {
        effect: String,
    },
    /// This scene now runs, named as it was applied.
    Scene {
        name: String,
    },
    /// This effect no longer runs, and nothing took its place.
    Stopped {
        effect: String,
    },
    /// Back to what the device had before a rule: this effect, or what no
    /// single name says, its regions or its layers alone.
    Back {
        effect: Option<String>,
    },
    LayerAdded {
        effect: String,
    },
    LayerChanged {
        effect: String,
    },
    LayerRemoved {
        effect: String,
    },
    LayersReordered,
    /// This effect left the library: what ran it here, a region's or a layer's
    /// included, stopped.
    Deleted {
        effect: String,
    },
    /// From 0 to 255, as the commands take it.
    Brightness {
        level: u8,
    },
    Split,
    Whole,
    /// *Send to the device*, on or off.
    Output {
        on: bool,
    },
    Controlled,
    Released,
}

/// Why it changed.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Cause {
    /// Someone, in the window.
    Window,
    /// Someone, from the notification area.
    Tray,
    /// A rule.
    Rule {
        part: Part,
        /// Its id, which opens it in the window (#543).
        rule: String,
        /// As someone wrote it; empty when they did not.
        name: String,
        /// The effect it shows, which names it then.
        effect: String,
        /// The signal it waits for, when it waits for one.
        #[serde(skip_serializing_if = "Option::is_none")]
        signal: Option<String>,
    },
    /// Candeo started, or the device came back: what was applied runs again.
    Resumed,
    /// An assistant, through MCP: someone agreed in the window, or lets
    /// assistants do it unasked.
    Assistant {
        /// The name it gave: a label it chooses, empty when it gave none.
        name: String,
    },
}

impl Cause {
    /// Follows a renamed effect: it names a rule nobody named.
    pub fn rename(&mut self, from: &str, to: &str) {
        match self {
            Self::Rule { effect, .. } if effect == from => to.clone_into(effect),
            _ => {}
        }
    }

    /// The same rule, once what it shows ends.
    pub fn over(&self) -> Self {
        match self {
            Self::Rule {
                rule, name, effect, ..
            } => Self::Rule {
                part: Part::Ended,
                rule: rule.clone(),
                name: name.clone(),
                effect: effect.clone(),
                signal: None,
            },
            other => other.clone(),
        }
    }
}

/// What a rule has to do with a change.
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    /// Its time or its signal came.
    Runs,
    /// Someone tried it by hand.
    Tried,
    /// It shows its effect no more, and not why: its time over, its signal gone,
    /// or the rule paused, changed, turned off or deleted. The scheduler only
    /// sees that it is not under way.
    Ended,
}

/// The last changes, managed by Tauri beside [`AppState`].
#[derive(Default)]
pub struct Activity(Mutex<Lines>);

#[derive(Default)]
struct Lines {
    /// The newest first.
    kept: VecDeque<Line>,
    /// The id of the next one.
    next: u64,
}

impl Lines {
    fn add(&mut self, mut line: Line) {
        line.id = self.next;
        self.next += 1;
        if self.kept.front().is_some_and(|last| continues(last, &line)) {
            self.kept.pop_front();
        }
        self.kept.push_front(line);
        self.kept.truncate(KEPT);
    }
}

/// Whether `line` goes on with the gesture `last` tells, and takes its place: a
/// brightness set again, a layer painted stroke by stroke, an effect applied
/// twice, or applied over the one just stopped for it.
///
/// Never for a layer added or removed: two of the same effect are two layers.
fn continues(last: &Line, line: &Line) -> bool {
    if (&last.device, &last.region, &last.cause) != (&line.device, &line.region, &line.cause) {
        return false;
    }
    match (&last.change, &line.change) {
        (Change::Brightness { .. }, Change::Brightness { .. }) => true,
        (Change::Stopped { .. }, Change::Effect { .. } | Change::Scene { .. }) => {
            // Not `<` alone: the clock may be set back between the two.
            (0..REPLACED_WITHIN_MS).contains(&(line.at - last.at))
        }
        (
            before @ (Change::Effect { .. }
            | Change::Scene { .. }
            | Change::LayerChanged { .. }
            | Change::LayersReordered),
            after,
        ) => before == after,
        _ => false,
    }
}

/// Adds what just changed on `device`, or on its `region`, and tells the window.
///
/// Nothing for a device that is not open: its lighting did not change, whatever
/// the settings now say of it.
pub(crate) fn record(
    app: &AppHandle,
    device: DeviceRef,
    region: Option<&str>,
    change: Change,
    cause: Cause,
) {
    let (Some(activity), Some(state)) = (app.try_state::<Activity>(), app.try_state::<AppState>())
    else {
        return;
    };
    let Ok(layout) = crate::find_layout(device) else {
        return;
    };
    if !state.is_open(device) {
        return;
    }
    activity.0.lock().unwrap().add(Line {
        id: 0,
        at: chrono::Local::now().timestamp_millis(),
        device: layout.name.to_string(),
        region: region
            .and_then(|id| layout.region(id))
            .map(|r| r.name.clone()),
        change,
        cause,
    });
    // Nobody listens while no window is open, which is no failure.
    let _ = app.emit(CHANGED, ());
}

/// The last changes, the newest first.
#[tauri::command]
pub fn list_activity(activity: tauri::State<'_, Activity>) -> Vec<Line> {
    activity.0.lock().unwrap().kept.iter().cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(at: i64, change: Change, cause: Cause) -> Line {
        Line {
            id: 0,
            at,
            device: "Keyboard".into(),
            region: None,
            change,
            cause,
        }
    }

    fn effect(name: &str) -> Change {
        Change::Effect {
            effect: name.into(),
        }
    }

    fn stopped(name: &str) -> Change {
        Change::Stopped {
            effect: name.into(),
        }
    }

    /// The changes kept once `lines` were added in that order, the newest first.
    fn kept(lines: impl IntoIterator<Item = Line>) -> Vec<Change> {
        let mut all = Lines::default();
        lines.into_iter().for_each(|l| all.add(l));
        all.kept.into_iter().map(|l| l.change).collect()
    }

    #[test]
    fn the_last_hundred_are_kept_the_newest_first() {
        let mut all = Lines::default();
        for i in 0..150 {
            all.add(line(i, effect(&i.to_string()), Cause::Window));
        }
        assert_eq!(all.kept.len(), 100);
        assert_eq!(all.kept[0].change, effect("149"));
        assert_eq!(all.kept[99].change, effect("50"));
        assert_eq!((all.kept[0].id, all.kept[99].id), (149, 50));
    }

    #[test]
    fn a_brightness_set_again_is_one_line() {
        let set = |at, level| line(at, Change::Brightness { level }, Cause::Window);
        assert_eq!(
            kept([set(0, 200), set(60_000, 100)]),
            [Change::Brightness { level: 100 }]
        );
        let mut elsewhere = set(60_000, 100);
        elsewhere.device = "Laptop".into();
        assert_eq!(kept([set(0, 200), elsewhere]).len(), 2);
    }

    /// The window stops the loop, then asks for the firmware effect.
    #[test]
    fn an_effect_replacing_the_one_just_stopped_is_one_line() {
        let wave = || effect("hardware:wave");
        assert_eq!(
            kept([
                line(0, stopped("shipped:Aurora"), Cause::Window),
                line(300, wave(), Cause::Window),
            ]),
            [wave()]
        );
        assert_eq!(
            kept([
                line(0, stopped("shipped:Aurora"), Cause::Window),
                line(60_000, wave(), Cause::Window),
            ]),
            [wave(), stopped("shipped:Aurora")]
        );
        assert_eq!(
            kept([
                line(0, stopped("shipped:Aurora"), Cause::Window),
                line(300, wave(), Cause::Tray),
            ])
            .len(),
            2
        );
    }

    /// Less than two seconds later, and not when the clock was set back in between.
    #[test]
    fn an_effect_replaces_the_one_stopped_within_two_seconds() {
        for (at, lines) in [(1_999, 1), (2_000, 2), (-1, 2)] {
            let both = [
                line(0, stopped("shipped:Aurora"), Cause::Window),
                line(at, effect("shipped:Clock"), Cause::Window),
            ];
            assert_eq!(kept(both).len(), lines, "{at} ms later");
        }
    }

    /// A scene takes the place of what was stopped for it, and of itself alone.
    #[test]
    fn a_scene_is_a_line_as_an_effect_is() {
        let scene = |name: &str| Change::Scene { name: name.into() };
        let both = [
            line(0, stopped("shipped:Aurora"), Cause::Window),
            line(300, scene("Calm"), Cause::Window),
            line(400, scene("Calm"), Cause::Window),
            line(500, scene("Other"), Cause::Window),
        ];
        assert_eq!(kept(both), [scene("Other"), scene("Calm")]);
        assert_eq!(
            serde_json::to_value(scene("Calm")).unwrap(),
            serde_json::json!({ "kind": "scene", "name": "Calm" })
        );
    }

    #[test]
    fn two_layers_of_one_effect_are_two_lines() {
        let clock = || "shipped:Clock".to_owned();
        for change in [
            Change::LayerAdded { effect: clock() },
            Change::LayerRemoved { effect: clock() },
        ] {
            let twice = [0, 1].map(|at| line(at, change.clone(), Cause::Window));
            assert_eq!(kept(twice).len(), 2);
        }
    }

    #[test]
    fn two_effects_are_two_lines() {
        let both = [effect("shipped:Aurora"), effect("shipped:Clock")];
        let lines = both.clone().map(|change| line(0, change, Cause::Window));
        let [first, then] = both;
        assert_eq!(kept(lines), [then, first]);
    }

    /// What the window reads: `kind` tells the shapes apart, and what is absent
    /// is left out.
    #[test]
    fn a_line_as_the_window_reads_it() {
        let rule = Cause::Rule {
            part: Part::Runs,
            rule: "r1".into(),
            name: "Doorbell".into(),
            effect: "shipped:Flash".into(),
            signal: Some("door".into()),
        };
        assert_eq!(
            serde_json::to_value(line(5, Change::Back { effect: None }, rule)).unwrap(),
            serde_json::json!({
                "id": 0,
                "at": 5,
                "device": "Keyboard",
                "change": { "kind": "back", "effect": null },
                "cause": {
                    "kind": "rule",
                    "part": "runs",
                    "rule": "r1",
                    "name": "Doorbell",
                    "effect": "shipped:Flash",
                    "signal": "door",
                },
            })
        );
    }

    /// The window listens to this name: `src/api/candeo.test.ts` holds it to the
    /// same one.
    #[test]
    fn the_window_is_told_under_this_name() {
        assert_eq!(CHANGED, "candeo://activity-changed");
    }

    /// Strokes on one layer, or an effect applied twice, are one line; the same
    /// on another region is another.
    #[test]
    fn a_gesture_gone_on_with_is_one_line() {
        let changed = || Change::LayerChanged {
            effect: "shipped:Clock".into(),
        };
        for change in [effect("shipped:Aurora"), changed(), Change::LayersReordered] {
            let again = [0, 60_000].map(|at| line(at, change.clone(), Cause::Window));
            assert_eq!(kept(again), std::slice::from_ref(&change));

            let mut lid = line(300, change.clone(), Cause::Window);
            lid.region = Some(candeo_device::Text::One("Lid".into()));
            let both = [line(0, change.clone(), Cause::Window), lid];
            assert_eq!(kept(both), [change.clone(), change]);
        }
    }
}
