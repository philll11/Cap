//! Undo and redo by keeping whole states.

use std::time::Duration;

/// Steps of the same kind within this time of each other become one.
const BURST: Duration = Duration::from_millis(600);

/// `K` names the kind of a step, for example "move mark 3".
#[derive(Clone, Debug)]
pub struct History<T, K> {
    current: T,
    undo: Vec<T>,
    redo: Vec<T>,
    burst: Option<(K, Duration)>,
}

impl<T: PartialEq, K: PartialEq> History<T, K> {
    pub fn new(state: T) -> Self {
        Self { current: state, undo: Vec::new(), redo: Vec::new(), burst: None }
    }

    pub fn current(&self) -> &T {
        &self.current
    }

    /// Records a finished step. Returns whether anything changed.
    ///
    /// With a `kind`, steps of that kind that follow each other quickly are undone together.
    /// `now` is the time since any fixed moment.
    pub fn commit(&mut self, state: T, kind: Option<K>, now: Duration) -> bool {
        let joins = matches!((&self.burst, &kind), (Some((last, at)), Some(new))
            if last == new && now.saturating_sub(*at) <= BURST);
        self.record(state, kind, joins, now)
    }

    /// Records a value that is still being typed. `change` always gets the state from before the typing began, so
    /// "50" does the same as "5" and then "50". The typing goes on until `end_burst` or a step of another kind.
    pub fn retype(&mut self, kind: K, change: impl FnOnce(&T) -> T) -> bool {
        let joins = self.burst.as_ref().is_some_and(|(last, _)| *last == kind);
        let before = self.undo.last().filter(|_| joins).unwrap_or(&self.current);
        let state = change(before);
        self.record(state, Some(kind), joins, Duration::ZERO)
    }

    fn record(&mut self, state: T, kind: Option<K>, joins: bool, now: Duration) -> bool {
        if state == self.current {
            return false;
        }
        if joins && let Some(before) = self.undo.pop_if(|before| *before == state) {
            // The burst ended where it began, for example after a nudge there and back.
            self.current = before;
            self.burst = None;
            return true;
        }
        let previous = std::mem::replace(&mut self.current, state);
        if !joins {
            self.undo.push(previous);
        }
        self.redo.clear();
        self.burst = kind.map(|k| (k, now));
        true
    }

    pub fn undo(&mut self) -> bool {
        self.burst = None;
        let Some(previous) = self.undo.pop() else { return false };
        self.redo.push(std::mem::replace(&mut self.current, previous));
        true
    }

    pub fn redo(&mut self) -> bool {
        self.burst = None;
        let Some(next) = self.redo.pop() else { return false };
        self.undo.push(std::mem::replace(&mut self.current, next));
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Ends a burst, so that the next step is undone on its own.
    pub fn end_burst(&mut self) {
        self.burst = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn undo_and_redo_are_exact() {
        let mut h: History<i32, ()> = History::new(0);
        assert!(h.commit(1, None, ms(0)));
        assert!(h.commit(2, None, ms(1)));
        assert!(!h.commit(2, None, ms(2)));
        assert!(h.undo() && h.undo() && !h.undo());
        assert_eq!(*h.current(), 0);
        assert!(h.redo() && h.redo() && !h.redo());
        assert_eq!(*h.current(), 2);
    }

    #[test]
    fn only_quick_steps_of_one_kind_join() {
        let mut h = History::new(0);
        h.commit(1, Some("nudge"), ms(0));
        h.commit(2, Some("nudge"), ms(500));
        h.commit(3, Some("nudge"), ms(1000));
        h.commit(4, Some("nudge"), ms(2000));
        h.commit(5, Some("colour"), ms(2100));
        let mut seen = vec![*h.current()];
        while h.undo() {
            seen.push(*h.current());
        }
        assert_eq!(seen, [5, 4, 3, 0]);
    }

    #[test]
    fn a_burst_that_cancels_itself_out_leaves_nothing() {
        let mut h = History::new(0);
        h.commit(1, None, ms(0));
        h.commit(2, Some("nudge"), ms(100));
        assert!(h.commit(1, Some("nudge"), ms(200)));
        h.commit(2, Some("nudge"), ms(300));
        assert!(h.undo() && *h.current() == 1);
        assert!(h.undo() && *h.current() == 0);
        assert!(!h.undo());
    }

    #[test]
    fn typing_starts_over_from_what_was_there_before() {
        let mut h = History::new(vec![1]);
        let add = |n: i32| move |before: &Vec<i32>| [before.as_slice(), &[n]].concat();
        assert!(h.retype("number", add(5)));
        assert!(h.retype("number", add(50)));
        assert_eq!(*h.current(), [1, 50]);
        h.end_burst();
        h.retype("number", add(7));
        assert_eq!(*h.current(), [1, 50, 7]);
        assert!(h.undo() && *h.current() == [1, 50]);
        assert!(h.undo() && *h.current() == [1]);
        assert!(!h.undo());
    }

    #[test]
    fn a_step_after_the_end_of_a_burst_stands_alone() {
        let mut h = History::new(0);
        h.commit(1, Some("nudge"), ms(0));
        h.end_burst();
        h.commit(2, Some("nudge"), ms(10));
        h.undo();
        assert_eq!(*h.current(), 1);
    }
}
