//! Numbering against a simple model of the same rules.

use cap_core::{
    document::MarkId,
    geometry::Point,
    numbering::{Badge, MAX_START, Numbers},
    style::{Color, Size},
};
use proptest::prelude::*;

#[derive(Clone, Debug)]
enum Op {
    Add,
    Remove(usize),
    Retain(u32),
    Set(usize, u32),
    Restart(u32),
    Restyle(usize, usize),
    RestyleCurrent(usize),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        4 => Just(Op::Add),
        2 => (0usize..30).prop_map(Op::Remove),
        1 => any::<u32>().prop_map(Op::Retain),
        2 => (0usize..30, prop_oneof![0u32..12, Just(99), Just(999), Just(5000)]).prop_map(|(a, b)| Op::Set(a, b)),
        2 => prop_oneof![0u32..12, Just(u32::MAX)].prop_map(Op::Restart),
        1 => (0usize..30, 0usize..8).prop_map(|(a, b)| Op::Restyle(a, b)),
        1 => (0usize..8).prop_map(Op::RestyleCurrent),
    ]
}

/// Every series as its start, its colour and its badges.
#[derive(Clone, Debug)]
struct Model {
    series: Vec<(u32, Color, Vec<MarkId>)>,
}
impl Model {
    fn find(&self, id: MarkId) -> (usize, usize) {
        for (s, x) in self.series.iter().enumerate() {
            if let Some(b) = x.2.iter().position(|i| *i == id) {
                return (s, b);
            }
        }
        panic!()
    }
    /// Only the last series can be empty, and a series that counts on from the one before it in the same colour
    /// belongs to it.
    fn tidy(&mut self) {
        let n = self.series.len();
        let mut i = 0;
        self.series.retain(|s| {
            i += 1;
            i == n || !s.2.is_empty()
        });
        for s in (1..self.series.len()).rev() {
            let (before, series) = (&self.series[s - 1], &self.series[s]);
            if before.0 + before.2.len() as u32 == series.0 && before.1 == series.1 {
                let (.., badges) = self.series.remove(s);
                self.series[s - 1].2.extend(badges);
            }
        }
    }
    fn shown(&self) -> Vec<(MarkId, u32, Color)> {
        self.series.iter().flat_map(|s| s.2.iter().enumerate().map(move |(i, id)| (*id, s.0 + i as u32, s.1))).collect()
    }
    fn next(&self) -> u32 {
        self.series.last().map_or(1, |s| s.0 + s.2.len() as u32)
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 1000, failure_persistence: None, ..Default::default() })]
    #[test]
    fn numbers_follow_the_model(ops in prop::collection::vec(op(), 1..60)) {
        let mut n = Numbers::default();
        let mut m = Model { series: vec![] };
        let mut id = 0;
        for op in ops {
            let ids: Vec<MarkId> = n.labels().map(|l| l.id).collect();
            match op {
                Op::Add => {
                    id += 1;
                    let expected = n.next();
                    let look = n.next_look().unwrap_or((Color::Red, Size::Medium));
                    n.add(Badge { id, center: Point::default() }, Color::Red, Size::Medium);
                    let got = n.get(id).unwrap();
                    prop_assert_eq!(got.number, expected);
                    prop_assert_eq!((got.color, got.size), look);
                    if m.series.is_empty() { m.series.push((1, Color::Red, vec![])); }
                    m.series.last_mut().unwrap().2.push(id);
                }
                Op::Remove(i) if !ids.is_empty() => {
                    let id = ids[i % ids.len()];
                    n.remove(id);
                    let (s, b) = m.find(id);
                    m.series[s].2.remove(b);
                    m.tidy();
                }
                Op::Retain(mask) => {
                    n.retain(|l| mask & (1 << (l.id % 32)) != 0);
                    for s in &mut m.series { s.2.retain(|id| mask & (1 << (id % 32)) != 0); }
                    m.tidy();
                }
                Op::Set(i, v) if !ids.is_empty() => {
                    let id = ids[i % ids.len()];
                    n.set_number(id, v);
                    prop_assert_eq!(n.get(id).unwrap().number, v.min(MAX_START));
                    let v = v.min(MAX_START);
                    let (s, b) = m.find(id);
                    if m.series[s].0 + b as u32 != v {
                        if b == 0 { m.series[s].0 = v; } else {
                            let tail = m.series[s].2.split_off(b);
                            let c = m.series[s].1;
                            m.series.insert(s + 1, (v, c, tail));
                        }
                        m.tidy();
                    }
                }
                Op::Restart(v) => {
                    let look = n.next_look().unwrap_or((Color::Red, Size::Medium));
                    n.restart_at(v, look.0, look.1);
                    let v = v.min(MAX_START);
                    prop_assert_eq!(n.next(), v);
                    if m.next() != v {
                        if m.series.last().is_some_and(|s| s.2.is_empty()) { m.series.last_mut().unwrap().0 = v; m.tidy(); }
                        else { m.series.push((v, look.0, vec![])) }
                    }
                }
                Op::Restyle(i, c) if !ids.is_empty() => {
                    let id = ids[i % ids.len()];
                    n.restyle(id, Some(Color::ALL[c]), None);
                    let (s, _) = m.find(id);
                    m.series[s].1 = Color::ALL[c];
                    m.tidy();
                }
                Op::RestyleCurrent(c) => {
                    n.restyle_current(Some(Color::ALL[c]), None);
                    if let Some(s) = m.series.last_mut() { s.1 = Color::ALL[c]; }
                    m.tidy();
                }
                _ => {}
            }
            let shown: Vec<_> = n.labels().map(|l| (l.id, l.number, l.color)).collect();
            prop_assert_eq!(shown, m.shown());
            prop_assert_eq!(n.next(), m.next());
            prop_assert_eq!(n.is_empty(), m.shown().is_empty());
        }
    }
}
