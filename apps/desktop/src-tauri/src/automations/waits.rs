//! What rules lasting *until one of their keys is pressed* wait for
//! (`docs/design/composition.md` §3.6).
//!
//! Such a rule is not read from its signal or its clock at each look, as the
//! others are: the signal may change, expire or be erased meanwhile, and the
//! layer still waits for someone. So what started it is kept here, in memory
//! only: Candeo quit, nothing waits.
//!
//! An occurrence is an [`Event`], and events of a kind are ordered. What was
//! read, or ended by *Resume*, is therefore a [`Mark`]: everything up to it is
//! done with, anything later is new, however soon it came.

use std::collections::{BTreeMap, HashMap, HashSet};

use candeo_device::Layout;
use chrono::{DateTime, TimeZone};

use super::resolver::{self, Occurrence, Rule, Trigger};
use crate::signals::store::Held;
use crate::DeviceRef;

/// What starts an occurrence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// A receipt of the rule's value, by its number in the store: the clock can
    /// be set back, and two receipts can share a millisecond.
    Receipt(u64),
    /// A match of the rule's clock, in epoch milliseconds.
    Match(i64),
}

/// A point in both orders of events.
#[derive(Clone, Copy, Debug)]
pub struct Mark {
    receipt: u64,
    at: i64,
}

impl Mark {
    const NOTHING: Self = Self {
        receipt: 0,
        at: i64::MIN,
    };

    /// Everything received so far, and every match up to `now`.
    pub fn now(now: i64) -> Self {
        Self {
            receipt: crate::signals::store::receipts(),
            at: now,
        }
    }

    /// Whether a try made at `at` came before it.
    pub fn covers_try(&self, at: i64) -> bool {
        at <= self.at
    }

    fn covers(&self, event: Event) -> bool {
        match event {
            Event::Receipt(n) => n <= self.receipt,
            Event::Match(at) => at <= self.at,
        }
    }

    fn reach(&mut self, other: Self) {
        self.receipt = self.receipt.max(other.receipt);
        self.at = self.at.max(other.at);
    }

    fn take(&mut self, event: Event) {
        match event {
            Event::Receipt(n) => self.receipt = self.receipt.max(n),
            Event::Match(at) => self.at = self.at.max(at),
        }
    }
}

struct Wait {
    event: Event,
    /// The trigger it came by: another one ends the wait.
    when: Trigger,
    since: i64,
    /// No key could end it at some look: it lasts the rule's seconds, for good.
    lasting: bool,
}

/// What admitting an occurrence looks at.
pub struct Look<'a, Tz: TimeZone> {
    pub now: &'a DateTime<Tz>,
    pub rules: &'a [Rule],
    pub paused: bool,
    pub signals: &'a BTreeMap<String, Held>,
    /// Whether key presses can be read on this system.
    pub keys: bool,
    pub tried: &'a HashMap<String, i64>,
}

#[derive(Default)]
pub struct Waits {
    waiting: HashMap<String, Wait>,
    /// What each rule read already, whatever came of it.
    read: HashMap<String, Mark>,
    /// What *Resume* ended on each device.
    resumed: HashMap<DeviceRef, Mark>,
    /// The rules a press may end now, their tries included.
    armed: HashSet<String>,
}

impl Waits {
    /// Drops the waits their rule ends, and starts those of what came since the
    /// last look.
    pub fn follow<Tz: TimeZone>(
        &mut self,
        look: &Look<Tz>,
        layout: &dyn Fn(DeviceRef) -> Option<&'static Layout>,
    ) {
        let now = look.now.timestamp_millis();
        let on = |rule: &Rule| !look.paused && rule.switched_on() && rule.until_pressed();
        self.waiting.retain(|id, wait| {
            let rule = look.rules.iter().find(|r| &r.id == id);
            rule.is_some_and(|r| on(r) && r.when == wait.when)
        });
        self.armed.clear();
        for rule in look.rules.iter().filter(|r| r.until_pressed()) {
            if on(rule) {
                if let Some((since, event)) = resolver::latest(rule, look.now, look.signals) {
                    let read = self.read.entry(rule.id.clone()).or_insert(Mark::NOTHING);
                    if !read.covers(event) {
                        read.take(event);
                        let wait = Wait {
                            event,
                            when: rule.when.clone(),
                            since,
                            lasting: false,
                        };
                        self.waiting.insert(rule.id.clone(), wait);
                    }
                }
            }
            let answerable = look.keys && rule.has_key(layout);
            let wait = self.waiting.get_mut(&rule.id);
            let waits = wait.is_some_and(|wait| {
                wait.lasting |= !answerable;
                !wait.lasting
            });
            if answerable && (waits || look.tried.contains_key(&rule.id)) {
                self.armed.insert(rule.id.clone());
            }
            let over = |w: &Wait| w.lasting && now >= w.since + rule.lasts_ms();
            if self.waiting.get(&rule.id).is_some_and(over) {
                self.waiting.remove(&rule.id);
            }
        }
    }

    /// What `rule` waits for on `device`, as the resolver lists it.
    pub fn occurrence(&self, rule: &Rule, device: DeviceRef, now: i64) -> Option<Occurrence> {
        let wait = self.waiting.get(&rule.id)?;
        let resumed = self.resumed.get(&device);
        if resumed.is_some_and(|mark| mark.covers(wait.event)) {
            return None;
        }
        // The clock set back leaves it in the past.
        let since = wait.since.min(now);
        let until = if wait.lasting {
            wait.since + rule.lasts_ms()
        } else {
            now + resolver::LOOK_MS
        };
        let occurrence = resolver::occurrence_of(rule, since, until, !wait.lasting)?;
        (now < until).then_some(Occurrence {
            waits: true,
            ..occurrence
        })
    }

    pub fn armed(&self) -> &HashSet<String> {
        &self.armed
    }

    /// A press ended `rule` everywhere, with all that came up to `mark`. What it
    /// waits for since stays.
    pub fn end(&mut self, rule: &str, mark: Mark) {
        if self.waiting.get(rule).is_some_and(|w| mark.covers(w.event)) {
            self.waiting.remove(rule);
        }
        self.armed.remove(rule);
        let read = self.read.entry(rule.to_owned()).or_insert(Mark::NOTHING);
        read.reach(mark);
    }

    /// *Resume* ended what came up to `mark` on `device`.
    pub fn resume(&mut self, device: DeviceRef, mark: Mark) {
        let resumed = self.resumed.entry(device).or_insert(Mark::NOTHING);
        resumed.reach(mark);
    }
}
