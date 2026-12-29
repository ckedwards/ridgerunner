//! A run's tabs after its files tab, each with a number of its own. An
//! agent names a tab by its number, so it stays with the tab for its life:
//! closing or moving one doesn't renumber the others, as their places in the
//! row would, and a number isn't used again.

use crate::workspace::Tab;
use std::ops::{Deref, DerefMut};

/// The tabs in the row's order, read as a slice of them. The files tab is 0,
/// so the first is 1.
#[derive(Default)]
pub struct Tabs {
    tabs: Vec<Tab>,
    /// Each tab's number, in the same order.
    numbers: Vec<u32>,
    /// The highest number given yet.
    last: u32,
}

impl Tabs {
    pub fn push(&mut self, tab: Tab) {
        self.insert(self.tabs.len(), tab);
    }

    pub fn insert(&mut self, index: usize, tab: Tab) {
        let number = self.take_number();
        self.tabs.insert(index, tab);
        self.numbers.insert(index, number);
    }

    /// The next number, for a tab, or for a page of the agent's with none,
    /// which it names the same way.
    pub fn take_number(&mut self) -> u32 {
        self.last += 1;
        self.last
    }

    pub fn remove(&mut self, index: usize) -> Tab {
        self.numbers.remove(index);
        self.tabs.remove(index)
    }

    /// Moves the tab at `from` to `to`, its number with it.
    pub fn reorder(&mut self, from: usize, to: usize) {
        crate::window::move_item(&mut self.tabs, from, to);
        crate::window::move_item(&mut self.numbers, from, to);
    }

    /// The number of the tab at `index`.
    pub fn number(&self, index: usize) -> u32 {
        self.numbers[index]
    }

    /// Where the tab numbered `number` is, if the run has it.
    pub fn numbered(&self, number: u32) -> Option<usize> {
        self.numbers.iter().position(|n| *n == number)
    }

    /// The highest number given yet, to go on from after a restart.
    pub fn last_number(&self) -> u32 {
        self.last
    }

    /// Puts back the numbers the tabs had before a restart, in the row's
    /// order, and the highest given then. A tab with none, or one another
    /// has, gets a new one.
    pub fn restore_numbers(&mut self, saved: &[Option<u32>], last: u32) {
        self.last = (saved.iter().flatten().copied()).fold(last, u32::max);
        self.numbers.clear();
        for i in 0..self.tabs.len() {
            let had = saved.get(i).copied().flatten();
            let number = had.filter(|n| *n > 0 && !self.numbers.contains(n));
            self.numbers.push(number.unwrap_or_else(|| {
                self.last += 1;
                self.last
            }));
        }
    }
}

impl Deref for Tabs {
    type Target = [Tab];

    fn deref(&self) -> &[Tab] {
        &self.tabs
    }
}

/// For changing a tab in its place: `reorder` moves one.
impl DerefMut for Tabs {
    fn deref_mut(&mut self) -> &mut [Tab] {
        &mut self.tabs
    }
}

impl Extend<Tab> for Tabs {
    fn extend<T: IntoIterator<Item = Tab>>(&mut self, tabs: T) {
        tabs.into_iter().for_each(|tab| self.push(tab));
    }
}

impl FromIterator<Tab> for Tabs {
    fn from_iter<T: IntoIterator<Item = Tab>>(tabs: T) -> Self {
        let mut all = Self::default();
        all.extend(tabs);
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabs(names: &[&str]) -> Tabs {
        let file = |name: &&str| Tab::File {
            path: name.to_string(),
            view: None,
            name: None,
        };
        names.iter().map(file).collect()
    }

    fn row(tabs: &Tabs) -> Vec<(u32, &str)> {
        (tabs.iter().enumerate())
            .map(|(i, tab)| match tab {
                Tab::File { path, .. } => (tabs.number(i), path.as_str()),
                _ => unreachable!(),
            })
            .collect()
    }

    #[test]
    fn a_tab_keeps_its_number_as_others_close_and_move() {
        let mut all = tabs(&["a", "b", "c"]);
        assert_eq!(row(&all), [(1, "a"), (2, "b"), (3, "c")]);
        all.remove(0);
        all.reorder(1, 0);
        assert_eq!(row(&all), [(3, "c"), (2, "b")]);
        all.remove(0);
        // The number of one closed isn't given again.
        all.extend(tabs(&["d"]).tabs);
        assert_eq!(row(&all), [(2, "b"), (4, "d")]);
        assert_eq!(all.numbered(4), Some(1));
        assert_eq!(all.numbered(3), None);
    }

    #[test]
    fn numbers_come_back_after_a_restart() {
        let mut all = tabs(&["a", "b", "c"]);
        all.restore_numbers(&[Some(5), None, Some(5)], 7);
        assert_eq!(row(&all), [(5, "a"), (8, "b"), (9, "c")]);
        all.extend(tabs(&["d"]).tabs);
        assert_eq!(all.number(3), 10);
        // Saved before tabs had numbers.
        let mut old = tabs(&["a", "b"]);
        old.restore_numbers(&[None, None], 0);
        assert_eq!(row(&old), [(1, "a"), (2, "b")]);
    }
}
