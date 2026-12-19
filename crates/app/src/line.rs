//! A line of text typed into one of the app's own fields, with a cursor the
//! arrow keys, Home, End and a click move.

/// The text and where the cursor is in it, as a byte offset on a character
/// boundary.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub text: String,
    pub cursor: usize,
}

impl Line {
    /// `text`, with the cursor at its end.
    pub fn new(text: String) -> Self {
        let cursor = text.len();
        Self { text, cursor }
    }

    /// The text before the cursor, the character under it, if any, and the
    /// text after that.
    pub fn split(&self) -> (&str, Option<char>, &str) {
        let (before, rest) = self.text.split_at(self.cursor);
        let under = rest.chars().next();
        (before, under, &rest[under.map_or(0, char::len_utf8)..])
    }

    /// Takes the keys it knows: whether it took `key`. `typed` is what the
    /// key types, if it types something.
    pub fn key(&mut self, key: &str, typed: Option<&str>) -> bool {
        match key {
            "left" => self.cursor = self.before(),
            "right" => self.cursor = self.after(),
            "home" => self.cursor = 0,
            "end" => self.cursor = self.text.len(),
            "backspace" => {
                let at = self.before();
                self.text.replace_range(at..self.cursor, "");
                self.cursor = at;
            }
            "delete" => {
                let to = self.after();
                self.text.replace_range(self.cursor..to, "");
            }
            _ => match typed {
                Some(typed) => {
                    let typed: String = typed.chars().filter(|c| !c.is_control()).collect();
                    self.text.insert_str(self.cursor, &typed);
                    self.cursor += typed.len();
                }
                None => return false,
            },
        }
        true
    }

    /// Puts the cursor at `at`, or the character boundary before it: a
    /// click.
    pub fn place(&mut self, at: usize) {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        self.cursor = at;
    }

    /// Where the character before the cursor starts.
    fn before(&self) -> usize {
        self.text[..self.cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    /// Where the character after the cursor ends.
    fn after(&self) -> usize {
        self.text[self.cursor..]
            .chars()
            .next()
            .map_or(self.cursor, |c| self.cursor + c.len_utf8())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_goes_in_at_the_cursor() {
        let mut line = Line::new("serer".into());
        line.key("left", None);
        line.key("left", None);
        line.key("v", Some("v"));
        assert_eq!(line.text, "server");
        assert_eq!(line.split(), ("serv", Some('e'), "r"));
    }

    #[test]
    fn keys_delete_and_move_by_characters_not_bytes() {
        let mut line = Line::new("añb".into());
        line.key("left", None);
        line.key("backspace", None);
        assert_eq!((line.text.as_str(), line.cursor), ("ab", 1));
        line.key("home", None);
        line.key("delete", None);
        assert_eq!((line.text.as_str(), line.cursor), ("b", 0));
        line.key("left", None);
        line.key("backspace", None);
        assert_eq!(line.cursor, 0);
        line.key("end", None);
        line.key("right", None);
        line.key("delete", None);
        assert_eq!((line.text.as_str(), line.cursor), ("b", 1));
        assert_eq!(line.split(), ("b", None, ""));
    }

    #[test]
    fn a_click_lands_on_a_character_boundary() {
        let mut line = Line::new("añb".into());
        line.place(2);
        assert_eq!(line.cursor, 1);
        line.place(99);
        assert_eq!(line.cursor, 4);
    }

    #[test]
    fn a_key_that_types_nothing_is_left_to_others() {
        let mut line = Line::new("a".into());
        assert!(!line.key("f2", None));
        assert!(line.key("tab", Some("\t")));
        assert_eq!(line.text, "a");
    }
}
