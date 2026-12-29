//! Rules, and the resolver deciding what they ask of a device at an instant.
//!
//! **Pure**: no clock, no device, no disk. Everything that changes the answer —
//! the instant, the rules, the pause, what someone tried — comes in as an
//! argument, so every case below is a unit test rather than an evening in front of
//! a keyboard waiting for the hour (`docs/design/inputs-and-automations.md` §3.4).
//!
//! # When: a cron expression
//!
//! A rule says when it applies with a cron expression and for how long each time:
//! `0 * * * *` for 10 seconds is the hour; `0 22 * * *` for 9 hours, the night;
//! `0 9-18 * * 1-5`, office hours. One trigger that already says everything a
//! schedule of our own would have grown into, one option at a time.
//!
//! # When: nobody uses the computer
//!
//! `idle` applies once the session has had no input — no key, no mouse — for some
//! minutes, and lasts as long as that holds (#179). How long it has been comes in
//! with the context: the system's own count, never key capture.
//!
//! # When: a signal says so
//!
//! `signal` applies while a value another program sent equals the one the rule
//! names — held while it does, or flashed for the rule's duration at each send
//! (#108). What is held comes in with the context, like idleness.
//!
//! # When: an application is in front
//!
//! `app` applies while a program's window is the one in front, once it has been
//! for a second (#476): see [`super::visits`].

use std::collections::{BTreeMap, HashMap};
use std::str::FromStr;

use candeo_device::Layout;
use chrono::{DateTime, TimeZone};
use croner::Cron;
use serde::{Deserialize, Serialize};

use super::visits::Visit;
use super::waits::{Event, Waits};
use crate::runtime::composition::{scancode, Blend};
use crate::signals::store::{valid_name, Held};
use crate::DeviceRef;

/// A rule, as `settings.json` holds it (§3.2).
///
/// > **Every hour** · **on** *DeathStalker V2 Pro* · **show** *Clock* · **for**
/// > *10 seconds*
///
/// It carries one of `show`, which takes the device's place, and `layer`, drawn
/// over what the device runs (`docs/design/composition.md` §3.6). `null` is
/// absent, for either.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
#[schemars(extend("oneOf" = [
    {
        "required": ["show"],
        "properties": { "show": { "type": "object" }, "layer": { "type": "null" } }
    },
    {
        "required": ["layer"],
        "properties": { "layer": { "type": "object" }, "show": { "type": "null" } }
    }
]))]
pub struct Rule {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Off unless said: a rule someone has not switched on does nothing, and the
    /// examples the interface offers start that way.
    #[serde(default)]
    pub enabled: bool,
    pub devices: Vec<DeviceRef>,
    pub when: Trigger,
    /// Shown instead of what the device runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<Show>,
    /// Drawn over what the device runs, which goes on under it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<RuleLayer>,
    #[serde(rename = "for", default)]
    pub lasts: Lasts,
    /// The game whose *while playing* this is, made on its card in the Games
    /// tab (`docs/design/game-state-integration.md` §4). The card finds its rule
    /// by it, and it keeps the rule on: see [`Rule::switched_on`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
}

/// When a rule applies.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Trigger {
    /// An occurrence starts each time the expression matches the local time: five
    /// fields, `minute hour day month weekday`, or six with seconds first.
    Cron { expr: String },
    /// Under way once nobody has used the computer for `minutes`, until someone
    /// does. The rule's duration does not apply, except to Try.
    Idle { minutes: u32 },
    /// Under way while the signal `name` equals `equals`, compared as text: from
    /// when that value was set, for as long as it holds — or, with `hold` off,
    /// for the rule's duration from each time it is received. There is no
    /// "becomes": the sender already chooses when to send.
    ///
    /// An empty `equals` is met by any value: *while `cs2.phase` is set*. No
    /// signal can hold an empty text — sending one erases it — so no rule
    /// written before meant anything else by it.
    Signal {
        name: String,
        equals: String,
        #[serde(default = "holds")]
        hold: bool,
    },
    /// Under way while a window of the program `name` is in front, once it has
    /// been read there for a second and until another, or none, has: one to two
    /// seconds after each change. The rule's duration does not apply, except to
    /// Try.
    App {
        /// The program's file name, `Code.exe`, whatever its case. Needed to
        /// check a rule; `list_automations` leaves it out.
        #[schemars(length(min = 1, max = 255))]
        name: String,
    },
}

fn holds() -> bool {
    true
}

/// What a rule shows: an effect id, as `activeEffects` names them, and its own
/// settings — never the ones saved for that effect on the device, since the
/// clock on the hour and the clock applied by hand need not look alike.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, schemars::JsonSchema)]
pub struct Show {
    pub effect: String,
    #[serde(default)]
    pub params: serde_json::Map<String, serde_json::Value>,
    /// Its parameters bound to a signal, as the gallery binds them for a device
    /// (§2.3.1): a rule carries its own, as it carries its own settings.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub bindings: crate::runtime::Bindings,
}

/// What a rule draws over the device's lighting: an effect with its own
/// settings, as [`Show`], and how it is drawn (`docs/design/composition.md`
/// §3.1). It is over every layer of the device's own, and none of them.
///
/// A field nobody knows is refused: read without it, the layer would light what
/// nobody chose.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RuleLayer {
    /// An effect Candeo draws: a firmware effect (`hardware:`) has nothing to
    /// be drawn over.
    #[schemars(length(min = 1), extend("not" = { "pattern": "^hardware:" }))]
    pub effect: String,
    #[serde(default)]
    pub params: serde_json::Map<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub bindings: crate::runtime::Bindings,
    /// Where it draws; absent, the whole device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<RuleMask>,
    /// Absent: `screen`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend: Option<Blend>,
    /// 0 to 100; absent, 100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(max = 100))]
    pub opacity: Option<u8>,
}

/// The lights a rule's layer may touch: a key group and keys, together. They
/// mean the same keys on every keyboard, where a region, an address or a saved
/// mask belongs to one device and a rule may name several.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("anyOf" = [
    { "required": ["group"] },
    { "required": ["keys"], "properties": { "keys": { "minItems": 1 } } }
]))]
pub struct RuleMask {
    /// A key group, by its id: `functionRow`.
    #[serde(
        default,
        deserialize_with = "named",
        skip_serializing_if = "Option::is_none"
    )]
    #[schemars(with = "String")]
    pub group: Option<String>,
    /// Keys by scancode, as definitions write them: `"01"`, `"e01d"`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<String>,
}

/// A name that is there: `null` is no group.
fn named<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<String>, D::Error> {
    String::deserialize(from).map(Some)
}

/// How long an occurrence lasts.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, schemars::JsonSchema)]
pub struct Lasts {
    /// With `untilPressed`, what *Try* lasts, and the rule where no key can end
    /// it.
    pub seconds: u32,
    /// The layer stays until one of the keys it lights is pressed. For a rule
    /// with `layer`, on a schedule or on a signal whose `hold` is false.
    #[serde(
        rename = "untilPressed",
        default,
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub until_pressed: bool,
}

impl Default for Lasts {
    fn default() -> Self {
        Self {
            seconds: 10,
            until_pressed: false,
        }
    }
}

impl Rule {
    /// Whether it runs when its time comes. A game's *while playing* is on as
    /// long as the game is connected, whatever `enabled` says: its card in Games
    /// sets it, and switched off in Automations it would leave the card showing a
    /// lighting that never comes.
    pub fn switched_on(&self) -> bool {
        self.enabled || self.game.is_some()
    }

    /// The rule's expression, parsed; or why it cannot be, in English, for the log
    /// and the interface.
    pub fn cron(&self) -> Result<Cron, String> {
        match &self.when {
            Trigger::Cron { expr } => Cron::from_str(expr)
                .map_err(|e| format!("\"{expr}\" is not a cron expression: {e}")),
            Trigger::Idle { .. } => Err("an idle rule has no cron expression".into()),
            Trigger::Signal { .. } => Err("a signal rule has no cron expression".into()),
            Trigger::App { .. } => Err("an application's rule has no cron expression".into()),
        }
    }

    /// What makes a rule unusable, in English.
    ///
    /// A broken rule stays in the file and does nothing (§3.4): dropping it would
    /// lose what someone wrote over a typo.
    pub fn problem(&self) -> Option<String> {
        match &self.when {
            Trigger::Cron { .. } => {
                if let Err(e) = self.cron() {
                    return Some(e);
                }
            }
            Trigger::Idle { minutes: 0 } => {
                return Some("idle means 1 minute or more without input".into())
            }
            Trigger::Idle { .. } => {}
            Trigger::Signal { name, .. } if !valid_name(name) => {
                return Some(format!("\"{name}\" is not a signal name"))
            }
            Trigger::Signal { .. } => {}
            // What was typed is not said again: it goes to the log and assistants.
            Trigger::App { name } if !crate::front::valid_name(name) => {
                return Some("the application is not a program's file name, as Code.exe".into())
            }
            Trigger::App { .. } if self.game.is_some() => {
                return Some("a game's rule waits for its game, not for an application".into())
            }
            Trigger::App { .. } => {}
        }
        if self.lasts.seconds == 0 {
            return Some("an occurrence lasts 1 second or more".into());
        }
        if self.lasts.until_pressed {
            let starts = match &self.when {
                Trigger::Cron { .. } => true,
                Trigger::Signal { hold, .. } => !hold,
                Trigger::Idle { .. } | Trigger::App { .. } => false,
            };
            if !starts || self.show.is_some() || self.game.is_some() {
                return Some(
                    "\"untilPressed\" is for a \"layer\" on a clock, or on a signal with \"hold\" \
                     false, and not for a game's rule"
                        .into(),
                );
            }
        }
        let (effect, bindings) = match (&self.show, &self.layer) {
            (Some(show), None) => (&show.effect, &show.bindings),
            (None, Some(layer)) => {
                if let Some(problem) = layer.problem() {
                    return Some(problem);
                }
                (&layer.effect, &layer.bindings)
            }
            (Some(_), Some(_)) => {
                return Some("a rule has a \"show\" or a \"layer\", not both".into())
            }
            (None, None) => return Some("a rule needs a \"show\" or a \"layer\"".into()),
        };
        if let Some(param) = bindings
            .iter()
            .find(|(_, source)| !crate::runtime::is_source(source))
            .map(|(param, _)| param)
        {
            return Some(format!("\"{param}\" is bound to no signal nor sound"));
        }
        if effect.is_empty() {
            return Some("the rule shows no effect".into());
        }
        if self.devices.is_empty() {
            return Some("the rule targets no device".into());
        }
        None
    }

    pub(super) fn lasts_ms(&self) -> i64 {
        i64::from(self.lasts.seconds) * 1000
    }

    /// Whether it lasts until a press, where one can come.
    pub(super) fn until_pressed(&self) -> bool {
        self.lasts.until_pressed && self.problem().is_none()
    }

    /// Whether one of its devices, open or not, has a key its layer lights.
    pub(super) fn has_key(&self, layout: &dyn Fn(DeviceRef) -> Option<&'static Layout>) -> bool {
        let Some(mask) = self.layer.as_ref().map(RuleLayer::mask) else {
            return false;
        };
        self.devices.iter().any(|&device| {
            layout(device).is_some_and(|l| !crate::runtime::overlays::keys_of(&mask, l).is_empty())
        })
    }
}

impl RuleLayer {
    /// What keeps it from being drawn anywhere, in English. Whether its mask
    /// lights something is each device's to say.
    fn problem(&self) -> Option<String> {
        if self.effect.starts_with("hardware:") {
            return Some(format!(
                "\"{}\" is a firmware effect, which cannot be a layer",
                self.effect
            ));
        }
        if let Some(opacity) = self.opacity.filter(|o| *o > 100) {
            return Some(format!("an opacity is 0 to 100, not {opacity}"));
        }
        let mask = self.mask.as_ref()?;
        if mask.group.is_none() && mask.keys.is_empty() {
            return Some("a mask names a key group or keys".into());
        }
        if let Some(group) = &mask.group {
            if candeo_device::groups::key_group(group).is_none() {
                return Some(format!("no key group is called \"{group}\""));
            }
        }
        mask.keys
            .iter()
            .find(|key| scancode(key).is_none())
            .map(|key| format!("\"{key}\" is not a scancode"))
    }

    /// The engine's mask, for asking a device whether it has such lights.
    pub fn mask(&self) -> crate::runtime::composition::Mask {
        let mask = self.mask.as_ref();
        crate::runtime::composition::Mask {
            group: mask.and_then(|m| m.group.clone()),
            keys: mask.map(|m| m.keys.clone()).unwrap_or_default(),
            ..Default::default()
        }
    }
}

/// Reads the rules of `settings.json` one by one.
///
/// They are kept raw in the file: one malformed rule — edited by hand, written
/// by a later version — must not make the whole file unreadable, since that
/// would leave the application silent at startup. Each comes back with its own
/// verdict instead.
pub fn parse(raw: &[serde_json::Value]) -> Vec<Result<Rule, String>> {
    raw.iter()
        .map(|value| {
            let rule: Rule = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
            match rule.problem() {
                Some(problem) => Err(problem),
                None => Ok(rule),
            }
        })
        .collect()
}

/// An occurrence of a rule under way on a device.
#[derive(Clone, Debug, PartialEq)]
pub struct Occurrence {
    pub rule: String,
    pub what: What,
    /// When it started, in epoch milliseconds.
    pub since: i64,
    /// When it ends, in epoch milliseconds.
    pub until: i64,
    /// It lasts while its trigger holds: `until` is only the next look, not an
    /// end anyone can announce.
    pub open: bool,
    /// Someone tried the rule by hand.
    pub tried: bool,
    /// Kept by [`super::waits`], which knows what ended it.
    pub waits: bool,
    /// The visit it is, of a rule that waits for an application.
    pub visit: Option<u64>,
}

impl Occurrence {
    /// Follows a renamed effect.
    pub fn rename(&mut self, from: &str, to: &str) {
        let effect = match &mut self.what {
            What::Show(show) => &mut show.effect,
            What::Layer(layer) => &mut layer.effect,
        };
        if effect == from {
            to.clone_into(effect);
        }
    }

    pub fn effect(&self) -> &str {
        match &self.what {
            What::Show(show) => &show.effect,
            What::Layer(layer) => &layer.effect,
        }
    }

    pub fn layer(&self) -> Option<&RuleLayer> {
        match &self.what {
            What::Show(_) => None,
            What::Layer(layer) => Some(layer),
        }
    }

    pub fn show(&self) -> Option<&Show> {
        match &self.what {
            What::Show(show) => Some(show),
            What::Layer(_) => None,
        }
    }
}

/// What a rule under way does to a device.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    /// Takes the place of what runs there.
    Show(Show),
    /// Is drawn over it.
    Layer(RuleLayer),
}

/// How far ahead an open occurrence — idle, a signal held, an application in
/// front — is known to last:
/// until the scheduler looks again, a second later.
pub(super) const LOOK_MS: i64 = 1000;

/// Everything, besides the device, the answer depends on.
pub struct Context<'a, Tz: TimeZone> {
    /// Now, on the local clock — what a cron expression is read against.
    pub now: DateTime<Tz>,
    pub rules: &'a [Rule],
    /// Pause automations: no expression applies. A rule tried by hand still does.
    pub paused: bool,
    /// Rules tried by hand, and when, in epoch milliseconds: each runs once, for
    /// its duration, switched on or not, paused or not — the gesture wins.
    pub tried: &'a HashMap<String, i64>,
    /// How long since the last input in the session, in milliseconds; `None`
    /// where the system does not say, and an idle rule then never applies.
    pub idle: Option<i64>,
    /// The signals held now. Expired ones may still be there; they apply no
    /// more.
    pub signals: &'a BTreeMap<String, Held>,
    /// The rules waiting for a press.
    pub waits: &'a Waits,
    /// The application in front, once settled.
    pub front: Option<&'a Visit>,
}

/// Every occurrence under way on `device` now, first the one that should run.
///
/// A rule tried by hand comes first; then the enabled rules, in their order,
/// which is their priority (§3.2). Several can be under way at once: which one
/// actually runs also depends on what someone dismissed, and that is the
/// scheduler's to know — it takes the first it has not.
pub fn active<Tz: TimeZone>(context: &Context<Tz>, device: DeviceRef) -> Vec<Occurrence> {
    let now = context.now.timestamp_millis();
    let usable = |rule: &&Rule| rule.devices.contains(&device) && rule.problem().is_none();

    let tried = context.rules.iter().filter(usable).filter_map(|rule| {
        let since = *context.tried.get(&rule.id)?;
        let until = since + rule.lasts_ms();
        let occurrence = occurrence_of(rule, since, until, false)?;
        (since <= now && now < until).then_some(Occurrence {
            tried: true,
            ..occurrence
        })
    });

    let scheduled = context
        .rules
        .iter()
        .filter(|rule| !context.paused && rule.switched_on())
        .filter(usable)
        .filter_map(|rule| match rule.when {
            _ if rule.lasts.until_pressed => context.waits.occurrence(rule, device, now),
            Trigger::Cron { .. } => {
                let (since, until) = occurrence(rule, &context.now)?;
                occurrence_of(rule, since, until, false)
            }
            Trigger::Idle { minutes } => {
                let since = idle_since(minutes, context.idle?, now)?;
                occurrence_of(rule, since, now + LOOK_MS, true)
            }
            Trigger::Signal {
                ref name,
                ref equals,
                hold,
            } => {
                let held = met(name, equals, context.signals, now)?;
                if hold {
                    occurrence_of(rule, held.since, now + LOOK_MS, true)
                } else {
                    let until = held.received + rule.lasts_ms();
                    occurrence_of(rule, held.received, until, false).filter(|_| now < until)
                }
            }
            Trigger::App { ref name } => {
                let visit = context.front.filter(|visit| visit.is_to(name))?;
                let occurrence = occurrence_of(rule, visit.since, now + LOOK_MS, true)?;
                Some(Occurrence {
                    visit: Some(visit.number),
                    ..occurrence
                })
            }
        });

    tried.chain(scheduled).collect()
}

/// The signal `name`, while it is held with the value `equals`.
fn met<'a>(
    name: &str,
    equals: &str,
    signals: &'a BTreeMap<String, Held>,
    now: i64,
) -> Option<&'a Held> {
    let held = signals.get(name)?;
    let alive = held.expires.is_none_or(|at| now < at);
    (alive && (equals.is_empty() || held.value.as_text() == equals)).then_some(held)
}

/// What a rule lasting until a press would start from now, and when it came:
/// the last match of its clock, or the last receipt of its value, as long as a
/// flash of its seconds would show it.
pub(super) fn latest<Tz: TimeZone>(
    rule: &Rule,
    now: &DateTime<Tz>,
    signals: &BTreeMap<String, Held>,
) -> Option<(i64, Event)> {
    match &rule.when {
        Trigger::Cron { .. } => {
            let (since, _) = occurrence(rule, now)?;
            Some((since, Event::Match(since)))
        }
        Trigger::Signal { name, equals, .. } => {
            let now = now.timestamp_millis();
            let held = met(name, equals, signals, now)?;
            let came = (held.received, Event::Receipt(held.receipt));
            (now < held.received + rule.lasts_ms()).then_some(came)
        }
        Trigger::Idle { .. } | Trigger::App { .. } => None,
    }
}

/// An occurrence of `rule`; none of one that does nothing, which
/// [`Rule::problem`] keeps out.
pub(super) fn occurrence_of(rule: &Rule, since: i64, until: i64, open: bool) -> Option<Occurrence> {
    let what = match (&rule.show, &rule.layer) {
        (Some(show), _) => What::Show(show.clone()),
        (None, layer) => What::Layer(layer.clone()?),
    };
    Some(Occurrence {
        rule: rule.id.clone(),
        what,
        since,
        until,
        open,
        tried: false,
        waits: false,
        visit: None,
    })
}

/// The occurrence of a rule under way at `now`, as `(since, until)`: the last
/// time its expression matched, when that was less than its duration ago.
///
/// Read backwards from now on the local clock, so "at 02:30" on a night the clock
/// jumps from 02:00 to 03:00 is the library's to settle, not an arithmetic of
/// ours on milliseconds.
fn occurrence<Tz: TimeZone>(rule: &Rule, now: &DateTime<Tz>) -> Option<(i64, i64)> {
    let cron = rule.cron().ok()?;
    let started = cron.find_previous_occurrence(now, true).ok()?;
    let since = started.timestamp_millis();
    let until = since + rule.lasts_ms();
    (now.timestamp_millis() < until).then_some((since, until))
}

/// When an idle rule's occurrence started — the instant the session had been idle
/// for `minutes` — or `None` while it has not been that long.
///
/// The same instant at every look while nobody touches anything, which is what
/// makes the scheduler read one idle stretch as one run.
fn idle_since(minutes: u32, idle_ms: i64, now: i64) -> Option<i64> {
    let threshold = i64::from(minutes) * 60_000;
    (idle_ms >= threshold).then(|| now - idle_ms + threshold)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signals::store::Scalar;
    use chrono::FixedOffset;

    const KEYBOARD: DeviceRef = DeviceRef {
        vid: 0x1532,
        pid: 0x0292,
    };
    const OTHER: DeviceRef = DeviceRef {
        vid: 0x1234,
        pid: 0x5678,
    };

    /// Paris in summer: a fixed offset, so the tests read the same on any
    /// machine and any runner.
    fn at(day: u32, hours: u32, minutes: u32, seconds: u32) -> DateTime<FixedOffset> {
        FixedOffset::east_opt(2 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 9, day, hours, minutes, seconds)
            .unwrap()
    }

    fn ms(time: DateTime<FixedOffset>) -> i64 {
        time.timestamp_millis()
    }

    fn rule(id: &str, expr: &str, seconds: u32) -> Rule {
        Rule {
            id: id.into(),
            name: String::new(),
            enabled: true,
            devices: vec![KEYBOARD],
            when: Trigger::Cron { expr: expr.into() },
            show: Some(Show {
                effect: format!("shipped:{id}"),
                params: serde_json::Map::new(),
                bindings: crate::runtime::Bindings::new(),
            }),
            layer: None,
            lasts: Lasts {
                seconds,
                until_pressed: false,
            },
            game: None,
        }
    }

    fn idle_rule(id: &str, minutes: u32) -> Rule {
        Rule {
            when: Trigger::Idle { minutes },
            ..rule(id, "0 * * * *", 10)
        }
    }

    struct Given {
        paused: bool,
        tried: HashMap<String, i64>,
        idle: Option<i64>,
        signals: BTreeMap<String, Held>,
    }

    impl Given {
        fn nothing() -> Self {
            Self {
                paused: false,
                tried: HashMap::new(),
                idle: Some(0),
                signals: BTreeMap::new(),
            }
        }

        fn first(
            &self,
            now: DateTime<FixedOffset>,
            rules: &[Rule],
            device: DeviceRef,
        ) -> Option<Occurrence> {
            active(
                &Context {
                    now,
                    rules,
                    paused: self.paused,
                    tried: &self.tried,
                    idle: self.idle,
                    signals: &self.signals,
                    waits: &Waits::default(),
                    front: None,
                },
                device,
            )
            .into_iter()
            .next()
        }
    }

    /// A rule as the tab writes it, read from the file.
    #[test]
    fn a_rule_reads_from_json() {
        let raw: serde_json::Value = serde_json::from_str(
            r#"{
              "id": "hourly", "name": "Hourly clock", "enabled": true,
              "devices": [{ "vid": 5426, "pid": 658 }],
              "when": { "kind": "cron", "expr": "0 * * * *" },
              "show": { "effect": "shipped:Clock", "params": {} },
              "for": { "seconds": 10 }
            }"#,
        )
        .unwrap();
        let parsed = parse(&[raw]);
        let rule = parsed[0].as_ref().expect("a valid rule");
        assert_eq!(rule.devices, vec![KEYBOARD]);
        assert_eq!(rule.lasts.seconds, 10);
    }

    /// Until a press: for a layer, on a clock or on a flash, and of nobody's game.
    /// The words of the file, kept as they were written.
    #[test]
    fn a_rule_lasts_until_a_press_where_it_can() {
        let cron = serde_json::json!({ "kind": "cron", "expr": "0 * * * *" });
        let signal = |hold: bool| serde_json::json!({ "kind": "signal", "name": "done", "equals": "", "hold": hold });
        let layer = || serde_json::json!({ "effect": "shipped:Clock", "params": {} });
        let raw = |when: serde_json::Value, how: &str, lasts: serde_json::Value| {
            serde_json::json!({
                "id": "a", "enabled": true, "devices": [{ "vid": 5426, "pid": 658 }],
                "when": when, how: layer(), "for": lasts
            })
        };
        let until =
            |value: serde_json::Value| serde_json::json!({ "seconds": 10, "untilPressed": value });
        let read = |raw| parse(&[raw]).remove(0);

        for when in [cron.clone(), signal(false)] {
            let rule = read(raw(when, "layer", until(true.into()))).expect("a valid rule");
            assert!(rule.lasts.until_pressed);
            let written = serde_json::to_value(&rule).unwrap();
            assert_eq!(written["for"], until(true.into()));
        }
        let mut game = raw(signal(false), "layer", until(true.into()));
        game["game"] = "cs2".into();
        for refused in [
            game,
            raw(cron.clone(), "show", until(true.into())),
            raw(signal(true), "layer", until(true.into())),
            raw(
                serde_json::json!({ "kind": "idle", "minutes": 5 }),
                "layer",
                until(true.into()),
            ),
        ] {
            let why = read(refused.clone()).expect_err("refused");
            assert!(why.contains("untilPressed"), "{refused}: {why}");
        }

        // Not asked for, nothing changes, wherever it is written.
        let usual = read(raw(signal(true), "show", until(false.into()))).expect("a valid rule");
        assert!(!usual.lasts.until_pressed);
        let usual = read(raw(cron.clone(), "layer", until(false.into()))).expect("a valid rule");
        assert!(!usual.lasts.until_pressed);
        let absent = read(raw(
            cron.clone(),
            "show",
            serde_json::json!({ "seconds": 10 }),
        ));
        let written = serde_json::to_value(absent.unwrap()).unwrap();
        assert_eq!(written["for"], serde_json::json!({ "seconds": 10 }));
        for unreadable in [
            serde_json::Value::Null,
            "yes".into(),
            1.into(),
            serde_json::json!({}),
            serde_json::json!([]),
        ] {
            let raw = raw(cron.clone(), "layer", until(unreadable.clone()));
            assert!(read(raw).is_err(), "{unreadable}");
        }
    }

    /// A rule names a program by its file name, and what is refused is not said
    /// again: the reason goes further than the window.
    #[test]
    fn a_rule_waits_for_a_program_by_its_file_name() {
        let raw = |name: &str| {
            serde_json::json!({
                "id": "a", "enabled": true, "devices": [{ "vid": 5426, "pid": 658 }],
                "when": { "kind": "app", "name": name },
                "show": { "effect": "shipped:Clock" }, "for": { "seconds": 10 }
            })
        };
        let read = |raw: &serde_json::Value| parse(std::slice::from_ref(raw)).remove(0);
        let rule = read(&raw("Code.exe")).expect("a valid rule");
        let written = serde_json::to_value(&rule).unwrap();
        assert_eq!(
            written["when"],
            serde_json::json!({ "kind": "app", "name": "Code.exe" })
        );

        let refused = "the application is not a program's file name, as Code.exe";
        for name in ["", " zebra.exe", r"zebra\zebra.exe", "zebra?.exe"] {
            assert_eq!(read(&raw(name)), Err(refused.into()), "{name}");
        }
        let mut game = raw("zebra.exe");
        game["game"] = "cs2".into();
        let why = read(&game).expect_err("refused");
        assert!(
            why.contains("game's rule") && !why.contains("zebra"),
            "{why}"
        );

        let mut waiting = raw("zebra.exe");
        waiting["layer"] = waiting["show"].take();
        waiting["for"]["untilPressed"] = true.into();
        let why = read(&waiting).expect_err("refused");
        assert!(
            why.contains("untilPressed") && !why.contains("zebra"),
            "{why}"
        );
        waiting["for"]["untilPressed"] = false.into();
        assert!(read(&waiting).is_ok());
    }

    /// A malformed rule comes back as an error beside the valid ones, rather
    /// than making the list unreadable; so does an expression that is not cron.
    #[test]
    fn a_broken_rule_does_not_take_the_others_with_it() {
        let good = serde_json::to_value(rule("Clock", "0 * * * *", 10)).unwrap();
        let bad_expr = serde_json::to_value(rule("Odd", "every hour", 10)).unwrap();
        let unreadable = serde_json::json!({ "id": "x", "when": "whenever", "show": 12 });
        let never = serde_json::to_value(rule("Never", "0 * * * *", 0)).unwrap();

        let parsed = parse(&[good, bad_expr, unreadable, never]);
        assert!(parsed[0].is_ok());
        assert!(
            parsed[1].as_ref().unwrap_err().contains("every hour"),
            "{:?}",
            parsed[1]
        );
        assert!(parsed[2].is_err());
        assert!(
            parsed[3].as_ref().unwrap_err().contains("1 second"),
            "{:?}",
            parsed[3]
        );
    }

    /// Absent, `for` is ten seconds and `enabled` is off.
    #[test]
    fn a_rule_says_little_and_gets_the_defaults() {
        let raw = serde_json::json!({
            "id": "hourly", "devices": [{ "vid": 5426, "pid": 658 }],
            "when": { "kind": "cron", "expr": "0 * * * *" },
            "show": { "effect": "shipped:Clock" }
        });
        let rule: Rule = serde_json::from_value(raw).unwrap();
        assert_eq!(rule.lasts.seconds, 10);
        assert!(!rule.enabled);
    }

    /// The hour for ten seconds: on the hour, not a second before, not one after.
    #[test]
    fn an_hourly_rule_interrupts_on_the_hour_for_its_duration() {
        let rules = [rule("Clock", "0 * * * *", 10)];
        let given = Given::nothing();

        let found = given
            .first(at(17, 10, 0, 5), &rules, KEYBOARD)
            .expect("on the hour");
        assert_eq!(found.since, ms(at(17, 10, 0, 0)));
        assert_eq!(found.until, ms(at(17, 10, 0, 10)));
        assert!(matches!(found.what, What::Show(show) if show.effect == "shipped:Clock"));

        assert!(
            given.first(at(17, 10, 0, 10), &rules, KEYBOARD).is_none(),
            "over"
        );
        assert!(
            given.first(at(17, 9, 59, 59), &rules, KEYBOARD).is_none(),
            "not yet"
        );
        assert!(
            given.first(at(17, 10, 0, 5), &rules, OTHER).is_none(),
            "another device"
        );
    }

    /// At 22:00 for nine hours is the night: still under way at 06:59 the next
    /// morning, over at seven.
    #[test]
    fn a_long_occurrence_runs_past_midnight() {
        let rules = [rule("Off", "0 22 * * *", 9 * 3600)];
        let given = Given::nothing();

        let night = given.first(at(17, 23, 30, 0), &rules, KEYBOARD).unwrap();
        assert_eq!(night.since, ms(at(17, 22, 0, 0)));
        assert_eq!(night.until, ms(at(18, 7, 0, 0)));

        let dawn = given.first(at(18, 6, 59, 59), &rules, KEYBOARD).unwrap();
        assert_eq!(dawn.since, night.since, "the same night");

        assert!(
            given.first(at(18, 7, 0, 0), &rules, KEYBOARD).is_none(),
            "seven"
        );
        assert!(
            given.first(at(18, 12, 0, 0), &rules, KEYBOARD).is_none(),
            "noon"
        );
    }

    /// Weekdays only: Thursday the 17th of September 2026 matches, Saturday the
    /// 19th does not.
    #[test]
    fn days_of_the_week_are_the_expression_s() {
        let rules = [rule("Clock", "0 9 * * 1-5", 60)];
        let given = Given::nothing();
        assert!(
            given.first(at(17, 9, 0, 30), &rules, KEYBOARD).is_some(),
            "Thursday"
        );
        assert!(
            given.first(at(19, 9, 0, 30), &rules, KEYBOARD).is_none(),
            "Saturday"
        );
    }

    /// Six fields: every thirty seconds, a five-second flash.
    #[test]
    fn seconds_are_a_sixth_field() {
        let rules = [rule("Flash", "*/30 * * * * *", 5)];
        let given = Given::nothing();
        assert!(given.first(at(17, 12, 0, 32), &rules, KEYBOARD).is_some());
        assert!(given.first(at(17, 12, 0, 36), &rules, KEYBOARD).is_none());
    }

    /// Every second for a second: an occurrence under way at every instant,
    /// each starting when the last ended — the scheduler strings them into one.
    #[test]
    fn back_to_back_occurrences_touch() {
        let rules = [rule("Clock", "* * * * * *", 1)];
        let given = Given::nothing();
        let first = given.first(at(17, 14, 0, 0), &rules, KEYBOARD).unwrap();
        let next = given.first(at(17, 14, 0, 1), &rules, KEYBOARD).unwrap();
        assert_eq!(next.since, first.until);
    }

    /// Two rules at once: both are under way, the first in the list first.
    #[test]
    fn rules_come_in_their_order() {
        let rules = [
            rule("Clock", "0 * * * *", 10),
            rule("Rain", "* * * * *", 30),
        ];
        let given = Given::nothing();
        let under_way = active(
            &Context {
                now: at(17, 10, 0, 5),
                rules: &rules,
                paused: false,
                tried: &given.tried,
                idle: given.idle,
                signals: &given.signals,
                waits: &Waits::default(),
                front: None,
            },
            KEYBOARD,
        );
        let order: Vec<&str> = under_way.iter().map(|i| i.rule.as_str()).collect();
        assert_eq!(order, ["Clock", "Rain"]);
    }

    fn signal_rule(id: &str, name: &str, equals: &str, hold: bool) -> Rule {
        Rule {
            when: Trigger::Signal {
                name: name.into(),
                equals: equals.into(),
                hold,
            },
            ..rule(id, "0 * * * *", 5)
        }
    }

    fn given_signal(name: &str, value: Scalar, since: i64, received: i64) -> Given {
        let mut given = Given::nothing();
        given.signals.insert(
            name.into(),
            Held {
                value,
                since,
                received,
                receipt: 1,
                expires: Some(received + 60_000),
            },
        );
        given
    }

    /// A rule as the tab writes it for a signal: held unless it says otherwise.
    #[test]
    fn a_signal_rule_reads_from_json_and_holds_by_default() {
        let raw = serde_json::json!({
            "id": "Build",
            "enabled": true,
            "devices": [{ "vid": 0x1532, "pid": 0x0292 }],
            "when": { "kind": "signal", "name": "build", "equals": "failed" },
            "show": { "effect": "shipped:Fixed gradient" }
        });
        let rule = parse(&[raw]).remove(0).unwrap();
        assert_eq!(rule.when, signal_rule("x", "build", "failed", true).when);
    }

    /// Held: from when the value was set, for as long as it is — a watcher
    /// re-sending it keeps the same start, so the scheduler reads one run.
    #[test]
    fn a_signal_rule_holds_while_the_value_does() {
        let set = at(17, 10, 0, 0).timestamp_millis();
        let now = at(17, 10, 0, 40);
        let given = given_signal("build", Scalar::Text("failed".into()), set, set + 30_000);
        let rules = [signal_rule("Build", "build", "failed", true)];

        let under_way = given.first(now, &rules, KEYBOARD).unwrap();
        assert_eq!(under_way.since, set);
        assert!(under_way.open);
        assert_eq!(under_way.until, now.timestamp_millis() + LOOK_MS);
    }

    /// No value to match: any value will do, as long as one is held — how a
    /// game's rule plays during a match.
    #[test]
    fn a_signal_rule_with_no_value_holds_while_any_is_set() {
        let set = at(17, 10, 0, 0).timestamp_millis();
        let now = at(17, 10, 0, 5);
        let rules = [signal_rule("Playing", "cs2.phase", "", true)];

        for value in [
            Scalar::Text("live".into()),
            Scalar::Number(3.0),
            Scalar::Flag(false),
        ] {
            let given = given_signal("cs2.phase", value, set, set + 15_000);
            assert!(given.first(now, &rules, KEYBOARD).is_some());
        }
        assert_eq!(Given::nothing().first(now, &rules, KEYBOARD), None);
    }

    #[test]
    fn another_value_or_no_value_applies_nothing() {
        let set = at(17, 10, 0, 0).timestamp_millis();
        let now = at(17, 10, 0, 1);
        let rules = [signal_rule("Build", "build", "failed", true)];

        let ok = given_signal("build", Scalar::Text("ok".into()), set, set);
        assert_eq!(ok.first(now, &rules, KEYBOARD), None);
        assert_eq!(Given::nothing().first(now, &rules, KEYBOARD), None);
    }

    #[test]
    fn an_expired_value_applies_no_more() {
        let set = at(17, 10, 0, 0).timestamp_millis();
        let given = given_signal("build", Scalar::Text("failed".into()), set, set);
        let rules = [signal_rule("Build", "build", "failed", true)];
        assert_eq!(given.first(at(17, 10, 1, 0), &rules, KEYBOARD), None);
    }

    /// Flashed: for the rule's duration from each receipt, so a doorbell rung
    /// again starts again.
    #[test]
    fn a_signal_flash_starts_at_each_receipt() {
        let set = at(17, 10, 0, 0).timestamp_millis();
        let rang = at(17, 10, 0, 20).timestamp_millis();
        let given = given_signal("doorbell", Scalar::Text("ring".into()), set, rang);
        let rules = [signal_rule("Door", "doorbell", "ring", false)];

        let flash = given.first(at(17, 10, 0, 23), &rules, KEYBOARD).unwrap();
        assert_eq!((flash.since, flash.until), (rang, rang + 5_000));
        assert!(!flash.open);
        assert_eq!(
            given.first(at(17, 10, 0, 26), &rules, KEYBOARD),
            None,
            "5 s later, over"
        );
    }

    #[test]
    fn a_number_sent_matches_the_text_a_rule_holds() {
        let set = at(17, 10, 0, 0).timestamp_millis();
        let given = given_signal("level", Scalar::Number(1.0), set, set);
        let rules = [signal_rule("Level", "level", "1", true)];
        assert!(given.first(at(17, 10, 0, 1), &rules, KEYBOARD).is_some());
    }

    #[test]
    fn a_signal_rule_names_a_valid_signal() {
        assert_eq!(
            signal_rule("Bad", "two words", "x", true)
                .problem()
                .as_deref(),
            Some("\"two words\" is not a signal name")
        );
    }

    /// Switched off or paused, a rule does nothing; tried by hand, it runs once
    /// all the same, ahead of everything scheduled.
    #[test]
    fn off_and_paused_rules_rest_but_a_try_runs() {
        let mut off = rule("Clock", "0 * * * *", 10);
        off.enabled = false;
        let rules = [off, rule("Rain", "* * * * *", 59)];
        let mut given = Given::nothing();
        assert_eq!(
            given
                .first(at(17, 10, 0, 5), &rules, KEYBOARD)
                .unwrap()
                .rule,
            "Rain"
        );

        given.paused = true;
        assert!(
            given.first(at(17, 10, 0, 5), &rules, KEYBOARD).is_none(),
            "paused"
        );

        given.tried.insert("Clock".into(), ms(at(17, 15, 12, 0)));
        let tried = given
            .first(at(17, 15, 12, 3), &rules, KEYBOARD)
            .expect("tried");
        assert_eq!(tried.rule, "Clock");
        assert_eq!(tried.until, ms(at(17, 15, 12, 10)));
        assert!(
            given.first(at(17, 15, 12, 10), &rules, KEYBOARD).is_none(),
            "once"
        );
    }

    /// A game's rule switched off before the switch was locked still runs:
    /// Games shows it as the lighting during a match.
    #[test]
    fn a_game_rule_runs_whatever_its_switch_says() {
        let mut playing = rule("Match", "* * * * *", 59);
        playing.enabled = false;
        playing.game = Some("cs2".into());
        assert!(playing.switched_on());
        let rules = [playing];
        assert_eq!(
            Given::nothing()
                .first(at(17, 10, 0, 5), &rules, KEYBOARD)
                .unwrap()
                .rule,
            "Match"
        );
    }

    /// A rule under way while `door` is held, with `branch` as its `show`, its
    /// `layer` or both.
    fn with_branch(branch: serde_json::Value) -> Result<Rule, String> {
        let mut raw = serde_json::json!({
            "id": "game", "enabled": true, "devices": [{ "vid": 5426, "pid": 658 }],
            "when": { "kind": "signal", "name": "door", "equals": "" }
        });
        for (key, value) in branch.as_object().unwrap() {
            raw[key] = value.clone();
        }
        parse(&[raw]).remove(0)
    }

    /// What a layer says is read; what it leaves out is the whole device,
    /// screened, fully opaque.
    #[test]
    fn a_layer_rule_reads_from_json() {
        let rule = with_branch(serde_json::json!({ "layer": {
            "effect": "shipped:Counter-Strike 2", "params": { "low": 25 },
            "bindings": { "colour": "signal:status" },
            "mask": { "group": "functionRow", "keys": ["29", "02"] },
            "blend": "cover", "opacity": 40
        } }))
        .expect("a valid rule");
        assert_eq!(rule.show, None);
        let layer = rule.layer.as_ref().expect("a layer");
        assert_eq!(layer.effect, "shipped:Counter-Strike 2");
        assert_eq!(layer.params["low"], 25);
        assert_eq!(layer.bindings["colour"], "signal:status");
        assert_eq!(layer.blend, Some(Blend::Cover));
        assert_eq!(layer.opacity, Some(40));
        let mask = layer.mask();
        assert_eq!(mask.group.as_deref(), Some("functionRow"));
        assert_eq!(mask.keys, ["29", "02"]);
        // Checked and drawn as a layer of the window is.
        assert_eq!(
            serde_json::to_value(crate::layers::LayerSpec::from(layer)).unwrap(),
            serde_json::json!({
                "effect": "shipped:Counter-Strike 2", "values": { "low": 25 },
                "bindings": { "colour": "signal:status" },
                "mask": { "group": "functionRow", "keys": ["29", "02"] },
                "blend": "cover", "opacity": 40
            })
        );
        // Written back as it was read, `show` left out rather than null.
        let written = serde_json::to_value(&rule).unwrap();
        assert!(written.get("show").is_none());
        assert_eq!(written["layer"]["mask"]["keys"][0], "29");

        for bare in [
            serde_json::json!({ "layer": { "effect": "a" } }),
            serde_json::json!({ "show": null, "layer": {
                "effect": "a", "mask": null, "blend": null, "opacity": null
            } }),
        ] {
            let layer = with_branch(bare).expect("valid").layer.expect("a layer");
            assert!(layer.mask().is_whole());
            assert_eq!((layer.blend, layer.opacity), (None, None));
            let spec = crate::layers::LayerSpec::from(&layer);
            let look = spec.look().checked().expect("a look");
            assert_eq!((look.blend, look.opacity), (Blend::Screen, 100));
            assert_eq!(
                (spec.mask, spec.blend, spec.opacity),
                (None, None, None),
                "left to the layers' own defaults"
            );
        }
    }

    /// What would light nothing, or what nobody chose, is refused with why, and
    /// the published schema refuses it too.
    #[test]
    fn a_layer_rule_that_cannot_draw_is_refused() {
        let show = serde_json::json!({ "effect": "a" });
        let layer = |field: &str, value: serde_json::Value| {
            let mut layer = serde_json::json!({ "effect": "a" });
            layer[field] = value;
            serde_json::json!({ "layer": layer })
        };
        let mask = |mask: serde_json::Value| layer("mask", mask);
        let refused = [
            (
                serde_json::json!({ "show": show, "layer": show }),
                "not both",
            ),
            (serde_json::json!({}), "needs a"),
            (
                serde_json::json!({ "show": null, "layer": null }),
                "needs a",
            ),
            (layer("effect", "hardware:off".into()), "firmware effect"),
            (layer("effect", "".into()), "no effect"),
            (layer("blend", "dodge".into()), "dodge"),
            (layer("opacity", 101.into()), "0 to 100"),
            (layer("opacity", (-1).into()), "-1"),
            (layer("opacity", 50.5.into()), "50.5"),
            (layer("params", serde_json::Value::Null), "null"),
            (layer("bindings", serde_json::Value::Null), "null"),
            (layer("follows", serde_json::Value::Null), "follows"),
            (
                layer("follows", serde_json::json!({ "source": "signal:lux" })),
                "follows",
            ),
            (mask(serde_json::json!({})), "names a key group or keys"),
            (
                mask(serde_json::json!({ "keys": [] })),
                "names a key group or keys",
            ),
            (mask(serde_json::json!({ "group": null })), "null"),
            (
                mask(serde_json::json!({ "group": null, "keys": ["01"] })),
                "null",
            ),
            (
                mask(serde_json::json!({ "group": "wasd", "saved": "m1" })),
                "saved",
            ),
            (
                mask(serde_json::json!({ "group": "wasd", "region": "lid" })),
                "region",
            ),
            (
                mask(serde_json::json!({ "group": "wasd", "lights": [1] })),
                "lights",
            ),
            (
                mask(serde_json::json!({ "group": "vowels" })),
                "no key group is called",
            ),
            (
                mask(serde_json::json!({ "keys": ["01", "escape"] })),
                "\"escape\" is not a scancode",
            ),
        ];
        for (branch, why) in refused {
            let error = with_branch(branch.clone()).expect_err(&branch.to_string());
            assert!(error.contains(why), "{branch}: {error}");
        }
        assert!(
            with_branch(serde_json::json!({ "show": null, "layer": { "effect": "a" } })).is_ok()
        );
        assert!(
            with_branch(serde_json::json!({ "layer": null, "show": { "effect": "a" } })).is_ok()
        );

        // The schema an assistant writes a rule from says the same, but for the
        // names it cannot know: groups, keys and an empty effect.
        let schema = serde_json::to_value(schemars::schema_for!(Rule)).unwrap();
        let schema = jsonschema::validator_for(&schema).expect("a schema");
        let written = |branch: serde_json::Value| {
            let mut raw = serde_json::json!({
                "id": "game", "enabled": true, "devices": [{ "vid": 5426, "pid": 658 }],
                "when": { "kind": "signal", "name": "door", "equals": "" }
            });
            for (key, value) in branch.as_object().unwrap() {
                raw[key] = value.clone();
            }
            schema.is_valid(&raw)
        };
        for allowed in [
            serde_json::json!({ "show": { "effect": "hardware:off" } }),
            serde_json::json!({ "show": null, "layer": { "effect": "a" } }),
            serde_json::json!({ "layer": { "effect": "a", "opacity": 40, "blend": "cover",
                "mask": { "group": "functionRow", "keys": ["29"] } } }),
        ] {
            assert!(written(allowed.clone()), "{allowed}");
        }
        for refused in [
            serde_json::json!({ "show": show, "layer": show }),
            serde_json::json!({}),
            layer("effect", "hardware:off".into()),
            layer("opacity", 101.into()),
            layer("follows", serde_json::Value::Null),
            mask(serde_json::json!({})),
            mask(serde_json::json!({ "keys": [] })),
            mask(serde_json::json!({ "group": null, "keys": ["01"] })),
        ] {
            assert!(!written(refused.clone()), "{refused}");
        }
    }

    /// An idle rule as the tab writes it, read from the file.
    #[test]
    fn an_idle_rule_reads_from_json() {
        let raw = serde_json::json!({
            "id": "away", "enabled": true, "devices": [{ "vid": 5426, "pid": 658 }],
            "when": { "kind": "idle", "minutes": 10 },
            "show": { "effect": "hardware:off" }
        });
        let parsed = parse(&[raw]);
        assert_eq!(
            parsed[0].as_ref().expect("a valid rule").when,
            Trigger::Idle { minutes: 10 }
        );
    }

    /// Ten minutes without input: not at nine fifty-nine, under way at ten, the
    /// same occurrence for as long as nothing is touched, over at the first input.
    #[test]
    fn an_idle_rule_holds_while_nobody_uses_the_computer() {
        let rules = [idle_rule("Away", 10)];
        let mut given = Given::nothing();

        given.idle = Some(9 * 60_000 + 59_000);
        assert!(
            given.first(at(17, 12, 0, 0), &rules, KEYBOARD).is_none(),
            "not yet"
        );

        given.idle = Some(10 * 60_000);
        let away = given
            .first(at(17, 12, 0, 0), &rules, KEYBOARD)
            .expect("ten minutes");
        assert_eq!(away.since, ms(at(17, 12, 0, 0)));
        assert!(away.open);

        given.idle = Some(25 * 60_000);
        let later = given.first(at(17, 12, 15, 0), &rules, KEYBOARD).unwrap();
        assert_eq!(later.since, away.since, "the same stretch");
        assert_eq!(
            later.until,
            ms(at(17, 12, 15, 1)),
            "known until the next look"
        );

        given.idle = Some(200);
        assert!(
            given.first(at(17, 12, 15, 1), &rules, KEYBOARD).is_none(),
            "someone is back"
        );
    }

    /// Where the system does not say how long it has been idle, an idle rule never
    /// applies; paused, it rests like any rule; zero minutes is not a rule.
    #[test]
    fn an_idle_rule_needs_the_system_to_say() {
        let rules = [idle_rule("Away", 10)];
        let mut given = Given::nothing();

        given.idle = None;
        assert!(
            given.first(at(17, 12, 0, 0), &rules, KEYBOARD).is_none(),
            "unavailable"
        );

        given.idle = Some(3_600_000);
        given.paused = true;
        assert!(
            given.first(at(17, 12, 0, 0), &rules, KEYBOARD).is_none(),
            "paused"
        );

        assert!(idle_rule("Never", 0)
            .problem()
            .is_some_and(|p| p.contains("1 minute")));
    }
}
