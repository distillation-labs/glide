//! Conservative model of the child editor's current ASCII prompt line.
//!
//! Terminal rendering and a child's private editor state are not observable, so any
//! unrecognized input invalidates the model until the line is reset.

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Trust {
    #[default]
    Known,
    Unknown,
}

/// Tracks the editable ASCII line and cursor when its state is still trustworthy.
#[derive(Debug, Default)]
pub(super) struct LineTracker {
    chars: Vec<char>,
    cursor: usize,
    trust: Trust,
}

impl LineTracker {
    pub(super) fn insert(&mut self, ch: char) {
        if self.trust == Trust::Unknown || self.cursor > self.chars.len() || !ch.is_ascii() {
            self.invalidate();
            return;
        }

        self.chars.insert(self.cursor, ch);
        self.cursor += 1;
    }

    pub(super) fn backspace(&mut self) {
        if self.trust == Trust::Unknown || self.cursor > self.chars.len() {
            self.invalidate();
            return;
        }
        if self.cursor > 0 {
            self.cursor -= 1;
            self.chars.remove(self.cursor);
        }
    }

    pub(super) fn delete(&mut self) {
        if self.trust == Trust::Unknown || self.cursor > self.chars.len() {
            self.invalidate();
            return;
        }
        if self.cursor < self.chars.len() {
            self.chars.remove(self.cursor);
        }
    }

    pub(super) fn move_left(&mut self) {
        if self.trust == Trust::Unknown || self.cursor > self.chars.len() {
            self.invalidate();
            return;
        }
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub(super) fn move_right(&mut self) {
        if self.trust == Trust::Unknown || self.cursor > self.chars.len() {
            self.invalidate();
            return;
        }
        self.cursor = (self.cursor + 1).min(self.chars.len());
    }

    pub(super) fn home(&mut self) {
        if self.trust == Trust::Unknown || self.cursor > self.chars.len() {
            self.invalidate();
            return;
        }
        self.cursor = 0;
    }

    pub(super) fn end(&mut self) {
        if self.trust == Trust::Unknown || self.cursor > self.chars.len() {
            self.invalidate();
            return;
        }
        self.cursor = self.chars.len();
    }

    pub(super) fn reset(&mut self) {
        self.chars.clear();
        self.cursor = 0;
        self.trust = Trust::Known;
    }

    /// Marks the model unusable until a new line can be established.
    pub(super) fn invalidate(&mut self) {
        self.trust = Trust::Unknown;
    }

    /// Returns the trailing ASCII word and range when the cursor is at line end.
    pub(super) fn current_word(&self) -> Option<(usize, usize, String)> {
        if self.trust != Trust::Known || self.cursor != self.chars.len() || self.cursor == 0 {
            return None;
        }

        let start = self.chars[..self.cursor]
            .iter()
            .rposition(|ch| ch.is_whitespace())
            .map_or(0, |index| index + 1);
        if start == self.cursor {
            return None;
        }

        let token = &self.chars[start..self.cursor];
        if !token.iter().all(char::is_ascii) {
            return None;
        }

        Some((start, self.cursor, token.iter().collect::<String>()))
    }

    /// Replaces a range at the trusted cursor; invalid ranges invalidate the model.
    pub(super) fn replace_range(&mut self, start: usize, end: usize, replacement: &str) {
        if self.trust != Trust::Known || start > end || end > self.chars.len() || end != self.cursor
        {
            self.invalidate();
            return;
        }

        self.chars
            .splice(start..end, replacement.chars().collect::<Vec<_>>());
        self.cursor = self.chars.len();
    }
}

#[cfg(test)]
mod tests {
    use super::{LineTracker, Trust};

    #[test]
    fn tracks_scalar_boundaries_for_multibyte_text() {
        let mut tracker = LineTracker::default();
        for ch in "abc".chars() {
            tracker.insert(ch);
        }
        tracker.replace_range(1, 3, "é");

        assert_eq!(tracker.chars, vec!['a', 'é']);
        assert_eq!(tracker.cursor, 2);
        assert_eq!(tracker.current_word(), None);
    }

    #[test]
    fn offers_only_a_complete_ascii_token_at_line_end() {
        let mut tracker = LineTracker::default();
        for ch in "first badword".chars() {
            tracker.insert(ch);
        }

        assert_eq!(
            tracker.current_word(),
            Some((6, 13, String::from("badword")))
        );
        tracker.move_left();
        assert_eq!(tracker.current_word(), None);
        tracker.end();
        tracker.insert('x');
        assert_eq!(
            tracker.current_word(),
            Some((6, 14, String::from("badwordx")))
        );
    }

    #[test]
    fn tracks_delete_home_end_backspace_and_reset_boundaries() {
        let mut tracker = LineTracker::default();
        for ch in "abc".chars() {
            tracker.insert(ch);
        }
        tracker.home();
        tracker.delete();
        tracker.end();
        tracker.backspace();
        assert_eq!(tracker.chars, vec!['b']);
        assert_eq!(tracker.cursor, 1);
        tracker.reset();
        assert!(tracker.chars.is_empty());
        assert_eq!(tracker.cursor, 0);
        assert_eq!(tracker.current_word(), None);
    }

    #[test]
    fn invalidates_for_non_ascii_and_combining_input_until_reset() {
        let mut tracker = LineTracker::default();
        tracker.insert('e');
        tracker.insert('\u{301}');
        assert_eq!(tracker.trust, Trust::Unknown);
        assert_eq!(tracker.current_word(), None);

        tracker.invalidate();
        tracker.reset();
        tracker.insert('w');
        assert_eq!(tracker.current_word(), Some((0, 1, String::from("w"))));
    }

    #[test]
    fn malformed_ranges_invalidate_tracking() {
        let mut tracker = LineTracker::default();
        tracker.insert('a');
        tracker.replace_range(0, 2, "b");
        assert_eq!(tracker.current_word(), None);
    }
}
