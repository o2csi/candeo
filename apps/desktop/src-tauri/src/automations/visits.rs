//! Which application is in front, for the rules that wait for one (#476).
//!
//! It is the one **settled**: read in front for a second without another
//! between, so that switching past a window changes no lighting. A **visit** is
//! the time it stays so. It has a number: what *Resume* ends is that visit,
//! however long it lasts, and never the next one, however soon.
//!
//! **Pure**: what is read, and when, come in as arguments.

use std::time::{Duration, Instant};

use crate::front::folded;

/// How long an application is in front before it counts.
const SETTLES: Duration = Duration::from_secs(1);

/// The settled application, since it settled.
#[derive(Clone, Debug, PartialEq)]
pub struct Visit {
    pub number: u64,
    /// In epoch milliseconds.
    pub since: i64,
    program: String,
}

impl Visit {
    pub fn is_to(&self, name: &str) -> bool {
        self.program == folded(name)
    }
}

#[derive(Default)]
pub struct Front {
    /// `None` when no application is.
    settled: Option<Visit>,
    /// What is in front instead, or nothing, and since when it was read.
    coming: Option<(Option<String>, Instant)>,
    visits: u64,
}

impl Front {
    /// `read` was in front at `at`, `now` on the computer's clock.
    pub fn look(&mut self, read: Option<&str>, at: Instant, now: i64) {
        let read = read.map(folded);
        if read.as_ref() == self.settled.as_ref().map(|v| &v.program) {
            self.coming = None;
            return;
        }
        let since = match &self.coming {
            Some((coming, since)) if *coming == read => *since,
            _ => at,
        };
        if at.duration_since(since) < SETTLES {
            self.coming = Some((read, since));
            return;
        }
        self.coming = None;
        self.settled = read.map(|program| {
            self.visits += 1;
            Visit {
                number: self.visits,
                since: now,
                program,
            }
        });
    }

    /// No rule waits for an application: what was in front is forgotten.
    pub fn forget(&mut self) {
        self.settled = None;
        self.coming = None;
    }

    pub fn settled(&self) -> Option<&Visit> {
        self.settled.as_ref()
    }

    /// When to look again for what is coming to settle.
    pub fn due(&self) -> Option<Instant> {
        self.coming.as_ref().map(|(_, since)| *since + SETTLES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// A second in front, without another between, whatever else woke the
    /// scheduler meanwhile. What is read as the second ends decides.
    #[test]
    fn an_application_settles_after_a_second_in_front() {
        let start = Instant::now();
        let mut front = Front::default();
        let mut look = |at: u64, read: Option<&str>| {
            front.look(read, start + ms(at), at as i64);
            (
                front.settled().map(|v| (v.number, v.since)),
                front.due().map(|due| (due - start).as_millis()),
            )
        };
        assert_eq!(look(0, None), (None, None));
        assert_eq!(look(300, Some("a.exe")), (None, Some(1_300)));
        assert_eq!(look(700, Some("A.exe")), (None, Some(1_300)));
        assert_eq!(look(1_299, Some("a.exe")), (None, Some(1_300)));
        // Another one as the second ends: it waits for its own.
        assert_eq!(look(1_300, Some("b.exe")), (None, Some(2_300)));
        assert_eq!(look(2_300, Some("b.exe")), (Some((1, 2_300)), None));
        // Gone and back within the second.
        assert_eq!(look(2_400, None), (Some((1, 2_300)), Some(3_400)));
        assert_eq!(look(3_300, Some("B.EXE")), (Some((1, 2_300)), None));
        // Two others in a row, none of them a second.
        assert_eq!(look(4_000, Some("a.exe")), (Some((1, 2_300)), Some(5_000)));
        assert_eq!(look(4_900, None), (Some((1, 2_300)), Some(5_900)));
        assert_eq!(look(5_000, Some("a.exe")), (Some((1, 2_300)), Some(6_000)));
        assert_eq!(look(5_999, None), (Some((1, 2_300)), Some(6_999)));
        assert_eq!(look(6_999, None), (None, None));
        // Its next visit is another one.
        look(7_000, Some("b.exe"));
        assert_eq!(look(8_000, Some("b.exe")), (Some((2, 8_000)), None));
    }

    #[test]
    fn a_name_matches_whole_and_whatever_its_case() {
        let start = Instant::now();
        let mut front = Front::default();
        front.look(Some("\u{3bf}\u{3b4}\u{3bf}\u{3c2}.exe"), start, 0);
        front.look(
            Some("\u{3bf}\u{3b4}\u{3bf}\u{3c2}.exe"),
            start + ms(1_000),
            0,
        );
        let visit = front.settled().unwrap();
        assert!(visit.is_to("\u{39f}\u{394}\u{39f}\u{3a3}.EXE"));
        assert!(!visit.is_to("\u{3b4}\u{3bf}\u{3c2}.exe"));

        front.forget();
        assert_eq!((front.settled(), front.due()), (None, None));
    }
}
