//! The text of the field that is being edited. Positions count UTF-16 units, as Windows does.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    text: Vec<u16>,
    caret: usize,
    anchor: usize,
    numeric: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Home,
    End,
}

impl Edit {
    /// Starts with everything selected, so that typing replaces the old value.
    pub fn new(text: &str, numeric: bool) -> Self {
        let text: Vec<u16> = text.encode_utf16().collect();
        Self { caret: text.len(), anchor: 0, text, numeric }
    }

    pub fn text(&self) -> String {
        String::from_utf16_lossy(&self.text)
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    pub fn selection(&self) -> std::ops::Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    pub fn selected(&self) -> String {
        String::from_utf16_lossy(&self.text[self.selection()])
    }

    pub fn select_all(&mut self) {
        (self.anchor, self.caret) = (0, self.text.len());
    }

    pub fn place(&mut self, position: usize, extend: bool) {
        self.caret = position.min(self.text.len());
        if !extend {
            self.anchor = self.caret;
        }
    }

    pub fn step(&mut self, motion: Motion, extend: bool) {
        let range = self.selection();
        let collapse = !extend && !range.is_empty();
        let to = match motion {
            Motion::Left if collapse => range.start,
            Motion::Right if collapse => range.end,
            Motion::Left => self.caret.saturating_sub(1),
            Motion::Right => self.caret + 1,
            Motion::Home => 0,
            Motion::End => self.text.len(),
        };
        self.place(to, extend);
    }

    /// Replaces the selection. Returns whether anything changed.
    pub fn insert(&mut self, text: &str) -> bool {
        let range = self.selection();
        let room = if self.numeric { 20 } else { 40_usize }.saturating_sub(self.text.len() - range.len());
        // What takes two units would need a caret that never stops between them.
        let fits = |c: &char| if self.numeric { c.is_ascii_graphic() } else { !c.is_control() && c.len_utf16() == 1 };
        let new: Vec<u16> = text.chars().filter(fits).take(room).map(|c| c as u16).collect();
        if new.is_empty() {
            return false;
        }
        let end = range.start + new.len();
        self.text.splice(range, new);
        self.place(end, false);
        true
    }

    /// Removes the selection, or the character before or after the caret.
    pub fn delete(&mut self, forward: bool) -> bool {
        if self.selection().is_empty() {
            self.step(if forward { Motion::Right } else { Motion::Left }, true);
        }
        let range = self.selection();
        if range.is_empty() {
            return false;
        }
        let start = range.start;
        self.text.drain(range);
        self.place(start, false);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_replaces_the_selection() {
        let mut edit = Edit::new("1.25", true);
        assert_eq!(edit.selected(), "1.25");
        assert!(edit.insert("3"));
        assert!(edit.insert(".5"));
        assert_eq!((edit.text().as_str(), edit.caret()), ("3.5", 3));
        assert!(!edit.insert("\n \t"));
        assert!(edit.insert(&"9".repeat(100)));
        assert_eq!(edit.text().len(), 20);
    }

    #[test]
    fn keys_move_select_and_delete() {
        let mut edit = Edit::new("-12", true);
        edit.step(Motion::Left, false);
        assert_eq!(edit.caret(), 0);
        assert!(!edit.delete(false));
        edit.step(Motion::Right, true);
        assert_eq!(edit.selected(), "-");
        assert!(edit.delete(true));
        assert_eq!(edit.text(), "12");
        edit.step(Motion::End, false);
        edit.step(Motion::Right, false);
        assert_eq!(edit.caret(), 2);
        assert!(edit.delete(false));
        edit.select_all();
        assert!(edit.delete(false));
        assert_eq!(edit, Edit { numeric: true, ..Edit::default() });
    }

    #[test]
    fn names_take_spaces_and_letters_of_any_language() {
        let mut edit = Edit::new("old name", false);
        assert!(edit.insert("Nachtf\u{e4}hrt \u{1f680}\n2"));
        assert_eq!(edit.text(), "Nachtf\u{e4}hrt 2");
        edit.insert(&"x".repeat(99));
        assert_eq!(edit.text().len(), 41);
    }
}
