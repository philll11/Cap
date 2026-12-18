//! Undo and redo against two plain lists.

use cap_core::history::History;
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, failure_persistence: None, ..Default::default() })]
    #[test]
    fn undo_and_redo_follow_a_model(ops in prop::collection::vec((0u8..6, 0u64..900, 0u8..2), 1..60)) {
        // Every state is unique, so "saved" is the same as "equal to the saved state".
        let mut h: History<u32, u8> = History::new(0);
        let (mut past, mut future, mut now, mut saved, mut fresh) = (vec![0u32], Vec::<u32>::new(), 0u64, 0u32, 0u32);
        let mut burst: Option<(u8, u64)> = None;
        for (op, wait, kind) in ops {
            now += wait;
            let at = std::time::Duration::from_millis(now);
            match op {
                0 => { prop_assert_eq!(h.undo(), past.len() > 1); if past.len() > 1 { future.push(past.pop().unwrap()); } burst = None; }
                1 => { prop_assert_eq!(h.redo(), !future.is_empty()); if let Some(f) = future.pop() { past.push(f); } burst = None; }
                2 => { h.mark_saved(); saved = *past.last().unwrap(); burst = None; }
                3 => { fresh += 1; h.commit(fresh, None, at); past.push(fresh); future.clear(); burst = None; }
                _ => {
                    fresh += 1;
                    h.commit(fresh, Some(kind), at);
                    if burst.is_some_and(|(k, t)| k == kind && now - t <= 600) { past.pop(); }
                    past.push(fresh); future.clear(); burst = Some((kind, now));
                }
            }
            prop_assert_eq!(h.current(), past.last().unwrap());
            prop_assert_eq!(h.is_saved(), *past.last().unwrap() == saved);
            prop_assert_eq!((h.can_undo(), h.can_redo()), (past.len() > 1, !future.is_empty()));
        }
    }
}
