//! Numbered badges.
//!
//! A badge never stores its number. The number is the start of its series plus its position in that series,
//! so deleting, undoing and cropping cannot leave gaps or duplicates.

use crate::{
    document::MarkId,
    geometry::Point,
    style::{Color, Size},
};

/// The largest number a person can type. Series can still count past it.
pub const MAX_START: u32 = 999;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Badge {
    pub id: MarkId,
    pub center: Point,
}

/// Badges that count on from each other and share one look.
#[derive(Clone, Debug, PartialEq)]
struct Series {
    start: u32,
    color: Color,
    size: Size,
    badges: Vec<Badge>,
}

impl Series {
    fn restyle(&mut self, color: Option<Color>, size: Option<Size>) {
        self.color = color.unwrap_or(self.color);
        self.size = size.unwrap_or(self.size);
    }
}

/// A badge together with what is derived from its series.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Label {
    pub id: MarkId,
    pub center: Point,
    pub number: u32,
    pub color: Color,
    pub size: Size,
}

/// Every series of a document. New badges join the last one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Numbers {
    series: Vec<Series>,
}

impl Numbers {
    pub fn is_empty(&self) -> bool {
        self.series.iter().all(|s| s.badges.is_empty())
    }

    pub fn labels(&self) -> impl DoubleEndedIterator<Item = Label> + '_ {
        self.series.iter().flat_map(|s| {
            s.badges.iter().enumerate().map(|(i, b)| Label {
                id: b.id,
                center: b.center,
                number: s.start + i as u32,
                color: s.color,
                size: s.size,
            })
        })
    }

    pub fn get(&self, id: MarkId) -> Option<Label> {
        self.labels().find(|l| l.id == id)
    }

    /// The number the next badge gets.
    pub fn next(&self) -> u32 {
        self.series.last().map_or(1, |s| s.start + s.badges.len() as u32)
    }

    /// The look the next badge gets, or `None` before the first one.
    pub fn next_look(&self) -> Option<(Color, Size)> {
        self.series.last().map(|s| (s.color, s.size))
    }

    /// Adds a badge to the current series. The colour and size only matter for the first badge of a document.
    pub fn add(&mut self, badge: Badge, color: Color, size: Size) {
        if self.series.is_empty() {
            self.series.push(Series { start: 1, color, size, badges: Vec::new() });
        }
        if let Some(current) = self.series.last_mut() {
            current.badges.push(badge);
        }
    }

    /// Makes the next badge start a new series at `number`.
    pub fn restart_at(&mut self, number: u32, color: Color, size: Size) {
        let number = number.min(MAX_START);
        if number == self.next() {
            return;
        }
        match self.series.last_mut() {
            Some(current) if current.badges.is_empty() => {
                current.start = number;
                self.tidy();
            }
            _ => self.series.push(Series { start: number, color, size, badges: Vec::new() }),
        }
    }

    /// Gives a badge a number. The badges after it in the same series follow on from it.
    pub fn set_number(&mut self, id: MarkId, number: u32) {
        let number = number.min(MAX_START);
        let Some((s, b)) = self.position(id) else { return };
        let series = &mut self.series[s];
        if series.start + b as u32 == number {
            return;
        }
        if b == 0 {
            series.start = number;
        } else {
            let badges = series.badges.split_off(b);
            let tail = Series { start: number, color: series.color, size: series.size, badges };
            self.series.insert(s + 1, tail);
        }
        self.tidy();
    }

    pub fn move_by(&mut self, id: MarkId, dx: f32, dy: f32) {
        if let Some((s, b)) = self.position(id) {
            let badge = &mut self.series[s].badges[b];
            badge.center = badge.center.offset(dx, dy);
        }
    }

    pub fn remove(&mut self, id: MarkId) -> bool {
        let found = self.position(id);
        if let Some((s, b)) = found {
            self.series[s].badges.remove(b);
            self.tidy();
        }
        found.is_some()
    }

    pub fn retain(&mut self, keep: impl Fn(&Label) -> bool) {
        let kept: Vec<MarkId> = self.labels().filter(keep).map(|l| l.id).collect();
        for series in &mut self.series {
            series.badges.retain(|b| kept.contains(&b.id));
        }
        self.tidy();
    }

    /// Changes the look of the series that contains `id`.
    pub fn restyle(&mut self, id: MarkId, color: Option<Color>, size: Option<Size>) {
        if let Some((s, _)) = self.position(id) {
            self.series[s].restyle(color, size);
            self.tidy();
        }
    }

    /// Changes the look of the series that the next badge joins.
    pub fn restyle_current(&mut self, color: Option<Color>, size: Option<Size>) {
        if let Some(current) = self.series.last_mut() {
            current.restyle(color, size);
            self.tidy();
        }
    }

    fn position(&self, id: MarkId) -> Option<(usize, usize)> {
        self.series
            .iter()
            .enumerate()
            .find_map(|(s, series)| series.badges.iter().position(|b| b.id == id).map(|b| (s, b)))
    }

    /// Drops empty series, and joins neighbours that count on from each other with the same look.
    ///
    /// Nobody can see a split between such neighbours, but deleting a badge would leave a gap there.
    /// An empty series only has a meaning at the end, where it holds the number of the next badge.
    fn tidy(&mut self) {
        let last = self.series.pop();
        self.series.retain(|s| !s.badges.is_empty());
        self.series.extend(last);
        self.series.dedup_by(|series, before| {
            let follows = before.start + before.badges.len() as u32 == series.start;
            let joins = follows && before.color == series.color && before.size == series.size;
            if joins {
                before.badges.append(&mut series.badges);
            }
            joins
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(count: u32) -> Numbers {
        let mut n = Numbers::default();
        for id in 1..=count {
            n.add(Badge { id, center: Point::new(id as f32, 0.0) }, Color::Red, Size::Medium);
        }
        n
    }

    fn shown(n: &Numbers) -> Vec<(MarkId, u32)> {
        n.labels().map(|l| (l.id, l.number)).collect()
    }

    #[test]
    fn deleting_closes_the_gap() {
        let mut n = placed(4);
        assert!(n.remove(2));
        assert_eq!(shown(&n), [(1, 1), (3, 2), (4, 3)]);
        assert_eq!(n.next(), 4);
    }

    #[test]
    fn typing_a_number_moves_the_badges_after_it() {
        let mut n = placed(4);
        n.set_number(3, 5);
        assert_eq!(shown(&n), [(1, 1), (2, 2), (3, 5), (4, 6)]);
        assert_eq!(n.next(), 7);
        n.remove(2);
        assert_eq!(shown(&n), [(1, 1), (3, 5), (4, 6)]);
    }

    #[test]
    fn typing_on_the_first_badge_moves_the_whole_series() {
        let mut n = placed(3);
        n.set_number(1, 0);
        assert_eq!(shown(&n), [(1, 0), (2, 1), (3, 2)]);
    }

    #[test]
    fn correcting_a_number_makes_the_series_whole_again() {
        let mut n = placed(4);
        n.set_number(3, 5);
        n.set_number(3, 3);
        n.remove(1);
        assert_eq!(shown(&n), [(2, 1), (3, 2), (4, 3)]);
        n.restyle(2, Some(Color::Blue), None);
        assert!(n.labels().all(|l| l.color == Color::Blue));
    }

    #[test]
    fn changing_the_first_number_joins_the_badges_behind_it() {
        let mut n = placed(4);
        n.set_number(3, 7);
        n.set_number(1, 5);
        assert_eq!(shown(&n), [(1, 5), (2, 6), (3, 7), (4, 8)]);
        n.remove(2);
        assert_eq!(shown(&n), [(1, 5), (3, 6), (4, 7)]);
    }

    #[test]
    fn a_deletion_that_makes_two_series_meet_joins_them() {
        let mut n = placed(5);
        n.set_number(4, 3);
        assert_eq!(shown(&n), [(1, 1), (2, 2), (3, 3), (4, 3), (5, 4)]);
        n.remove(3);
        n.remove(1);
        assert_eq!(shown(&n), [(2, 1), (4, 2), (5, 3)]);
    }

    #[test]
    fn putting_the_next_number_back_makes_the_series_whole_again() {
        let mut n = placed(3);
        n.restart_at(5, Color::Red, Size::Medium);
        n.restart_at(4, Color::Red, Size::Medium);
        n.add(Badge { id: 4, center: Point::default() }, Color::Red, Size::Medium);
        n.remove(2);
        assert_eq!(shown(&n), [(1, 1), (3, 2), (4, 3)]);
    }

    #[test]
    fn restarting_keeps_existing_badges() {
        let mut n = placed(3);
        n.restart_at(1, Color::Blue, Size::Medium);
        assert_eq!(n.next(), 1);
        n.add(Badge { id: 9, center: Point::default() }, Color::Red, Size::Small);
        assert_eq!(shown(&n), [(1, 1), (2, 2), (3, 3), (9, 1)]);
        assert_eq!(n.get(9).unwrap().color, Color::Blue);
    }

    #[test]
    fn changing_the_next_number_twice_leaves_one_empty_series() {
        let mut n = placed(1);
        n.restart_at(7, Color::Red, Size::Medium);
        n.restart_at(9, Color::Red, Size::Medium);
        assert_eq!(n.series.len(), 2);
        assert_eq!(n.next(), 9);
    }

    #[test]
    fn a_colour_applies_to_the_whole_series_only() {
        let mut n = placed(2);
        n.restart_at(1, Color::Red, Size::Medium);
        n.add(Badge { id: 3, center: Point::default() }, Color::Red, Size::Medium);
        n.restyle(1, Some(Color::Green), None);
        let colors: Vec<Color> = n.labels().map(|l| l.color).collect();
        assert_eq!(colors, [Color::Green, Color::Green, Color::Red]);
    }

    #[test]
    fn deleting_every_badge_starts_at_the_same_number_again() {
        let mut n = placed(2);
        n.set_number(1, 5);
        n.remove(1);
        n.remove(2);
        assert!(n.is_empty());
        assert_eq!(n.next(), 5);
    }
}
