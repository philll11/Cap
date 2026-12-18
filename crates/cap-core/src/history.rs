//! Undo and redo by keeping whole states.

use std::time::Duration;

/// Steps of the same kind within this time of each other become one.
const BURST: Duration = Duration::from_millis(600);

#[derive(Clone, Debug)]
struct Entry<T> {
    state: T,
    /// Differs for every state that ever existed, so "is this what was saved" is one comparison.
    revision: u64,
}

/// `K` names the kind of a step, for example "move mark 3".
#[derive(Clone, Debug)]
pub struct History<T, K> {
    current: Entry<T>,
    undo: Vec<Entry<T>>,
    redo: Vec<Entry<T>>,
    last_revision: u64,
    saved_revision: u64,
    burst: Option<(K, Duration)>,
}

impl<T: PartialEq, K: PartialEq> History<T, K> {
    pub fn new(state: T) -> Self {
        Self {
            current: Entry { state, revision: 0 },
            undo: Vec::new(),
            redo: Vec::new(),
            last_revision: 0,
            saved_revision: 0,
            burst: None,
        }
    }

    pub fn current(&self) -> &T {
        &self.current.state
    }

    /// Records a finished step. Returns whether anything changed.
    ///
    /// With a `kind`, steps of that kind that follow each other quickly are undone together.
    /// `now` is the time since any fixed moment.
    pub fn commit(&mut self, state: T, kind: Option<K>, now: Duration) -> bool {
        if state == self.current.state {
            return false;
        }
        let joins = matches!((&self.burst, &kind), (Some((last, at)), Some(new))
            if last == new && now.saturating_sub(*at) <= BURST);
        if joins && let Some(before) = self.undo.pop_if(|before| before.state == state) {
            // The burst ended where it began, for example after a nudge there and back.
            self.current = before;
            self.burst = None;
            return true;
        }
        self.last_revision += 1;
        let previous = std::mem::replace(&mut self.current, Entry { state, revision: self.last_revision });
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

    pub fn mark_saved(&mut self) {
        self.saved_revision = self.current.revision;
        self.burst = None;
    }

    pub fn is_saved(&self) -> bool {
        self.saved_revision == self.current.revision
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
        h.mark_saved();
        h.commit(2, Some("nudge"), ms(100));
        assert!(h.commit(1, Some("nudge"), ms(200)));
        assert!(h.is_saved());
        h.commit(2, Some("nudge"), ms(300));
        assert!(h.undo() && *h.current() == 1);
        assert!(h.undo() && *h.current() == 0);
        assert!(!h.undo());
    }

    #[test]
    fn saving_is_remembered_across_undo() {
        let mut h: History<i32, ()> = History::new(0);
        assert!(h.is_saved());
        h.commit(1, None, ms(0));
        h.mark_saved();
        h.commit(2, None, ms(1));
        assert!(!h.is_saved());
        h.undo();
        assert!(h.is_saved());
        h.undo();
        h.commit(1, None, ms(2));
        assert!(!h.is_saved());
    }

    #[test]
    fn a_step_after_saving_never_joins_the_saved_state() {
        let mut h = History::new(0);
        h.commit(1, Some("nudge"), ms(0));
        h.mark_saved();
        h.commit(2, Some("nudge"), ms(10));
        h.undo();
        assert_eq!(*h.current(), 1);
        assert!(h.is_saved());
    }
}
