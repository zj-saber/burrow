//! Which rows are selected, with Explorer's rules: a click selects one row, Ctrl+click
//! toggles one, Shift+click selects from the anchor (Ctrl+Shift adds that range), arrows move
//! and select, Shift+arrows extend, Ctrl+arrows only move; a box dragged over the list
//! selects the rows it crosses (Ctrl+drag adds them to what was selected).

#[derive(Default, Debug)]
pub struct Selection {
    sel: Vec<bool>,
    anchor: Option<usize>,
    /// what was selected when a Ctrl+drag box started
    base: Vec<bool>,
}

impl Selection {
    pub fn reset(&mut self, rows: usize) {
        self.sel = vec![false; rows];
        self.anchor = None;
    }

    pub fn is_selected(&self, i: usize) -> bool {
        self.sel.get(i).copied().unwrap_or(false)
    }

    pub fn count(&self) -> usize {
        self.sel.iter().filter(|s| **s).count()
    }

    pub fn indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.sel.iter().enumerate().filter(|(_, s)| **s).map(|(i, _)| i)
    }

    pub fn only(&mut self, i: usize) {
        self.sel.iter_mut().for_each(|s| *s = false);
        if let Some(s) = self.sel.get_mut(i) {
            *s = true;
            self.anchor = Some(i);
        }
    }

    pub fn set(&mut self, i: usize, on: bool) {
        if let Some(s) = self.sel.get_mut(i) {
            *s = on;
        }
    }

    pub fn clear(&mut self) {
        self.sel.iter_mut().for_each(|s| *s = false);
    }

    pub fn all(&mut self) {
        self.sel.iter_mut().for_each(|s| *s = true);
    }

    /// Ctrl+I: what was selected isn't, and the rest is.
    pub fn invert(&mut self) {
        self.sel.iter_mut().for_each(|s| *s = !*s);
    }

    fn range(&mut self, i: usize, add: bool) {
        let a = self.anchor.unwrap_or(i);
        if !add {
            self.clear();
        }
        for k in a.min(i)..=a.max(i).min(self.sel.len().saturating_sub(1)) {
            self.sel[k] = true;
        }
    }

    /// A click on row i.
    pub fn click(&mut self, i: usize, ctrl: bool, shift: bool) {
        if i >= self.sel.len() {
            return;
        }
        match (ctrl, shift) {
            (false, false) => self.only(i),
            (true, false) => {
                self.sel[i] = !self.sel[i];
                self.anchor = Some(i);
            }
            (_, true) => self.range(i, ctrl),
        }
    }

    /// The keyboard moved the current row to i.
    pub fn moved(&mut self, i: usize, ctrl: bool, shift: bool) {
        if i >= self.sel.len() {
            return;
        }
        match (ctrl, shift) {
            (_, true) => self.range(i, false),
            (true, false) => {}
            (false, false) => self.only(i),
        }
    }

    pub fn toggle(&mut self, i: usize) {
        if let Some(s) = self.sel.get_mut(i) {
            *s = !*s;
            self.anchor = Some(i);
        }
    }

    pub fn box_start(&mut self, ctrl: bool) {
        self.base = if ctrl { self.sel.clone() } else { vec![false; self.sel.len()] };
    }

    /// The box (Thumbnails, River) now crosses these rows.
    pub fn box_items(&mut self, items: impl Iterator<Item = usize>) {
        self.sel.clone_from(&self.base);
        let mut first = None;
        for k in items {
            if k < self.sel.len() {
                self.sel[k] = true;
                first.get_or_insert(k);
            }
        }
        if first.is_some() {
            self.anchor = first;
        }
    }

    /// The box now crosses rows first..=last (none if first > last).
    pub fn box_rows(&mut self, first: i64, last: i64) {
        self.sel.clone_from(&self.base);
        if self.sel.is_empty() {
            return;
        }
        let first = first.max(0) as usize;
        let last = last.min(self.sel.len() as i64 - 1);
        if last < 0 {
            return;
        }
        for k in first..=last as usize {
            self.sel[k] = true;
        }
        self.anchor = Some(first);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(s: &Selection) -> Vec<usize> {
        s.indices().collect()
    }

    #[test]
    fn clicks() {
        let mut s = Selection::default();
        s.reset(10);
        s.click(2, false, false);
        assert_eq!(on(&s), [2]);
        s.click(5, false, true);
        assert_eq!(on(&s), [2, 3, 4, 5]);
        s.click(0, false, true); // the anchor stays at 2
        assert_eq!(on(&s), [0, 1, 2]);
        s.click(7, true, false);
        assert_eq!(on(&s), [0, 1, 2, 7]);
        s.click(9, true, true); // Ctrl+Shift adds 7..9
        assert_eq!(on(&s), [0, 1, 2, 7, 8, 9]);
        s.click(1, true, false);
        assert_eq!(on(&s), [0, 2, 7, 8, 9]);
        s.click(4, false, false);
        assert_eq!(on(&s), [4]);
        s.click(99, false, false); // past the end: nothing changes
        assert_eq!(on(&s), [4]);
    }

    #[test]
    fn keys() {
        let mut s = Selection::default();
        s.reset(10);
        s.moved(3, false, false);
        s.moved(5, false, true);
        assert_eq!(on(&s), [3, 4, 5]);
        s.moved(1, false, true);
        assert_eq!(on(&s), [1, 2, 3]);
        s.moved(8, true, false); // Ctrl+arrow: moves only
        assert_eq!(on(&s), [1, 2, 3]);
        s.toggle(8); // Ctrl+Space
        assert_eq!(on(&s), [1, 2, 3, 8]);
        s.all();
        assert_eq!(s.count(), 10);
        s.moved(0, false, false);
        assert_eq!(on(&s), [0]);
    }

    #[test]
    fn drag_box() {
        let mut s = Selection::default();
        s.reset(10);
        s.click(8, false, false);
        s.box_start(false);
        s.box_rows(2, 4);
        assert_eq!(on(&s), [2, 3, 4]);
        s.box_rows(2, 3); // dragging back shrinks it
        assert_eq!(on(&s), [2, 3]);
        s.box_rows(5, 4); // crosses nothing
        assert!(on(&s).is_empty());
        s.click(8, false, false);
        s.box_start(true); // Ctrl: adds to what was selected
        s.box_rows(0, 1);
        assert_eq!(on(&s), [0, 1, 8]);
        s.box_rows(7, 50); // past the end is clamped
        assert_eq!(on(&s), [7, 8, 9]);
    }
}
