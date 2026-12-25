use std::fmt::{self, Write as _};

pub(crate) struct Escaped<'a>(pub(crate) &'a str);

impl fmt::Display for Escaped<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for character in self.0.chars() {
            if character.is_control() || changes_text_direction(character) {
                write!(f, "{}", character.escape_default())?;
            } else {
                f.write_char(character)?;
            }
        }
        Ok(())
    }
}

fn changes_text_direction(character: char) -> bool {
    matches!(
        character,
        '\u{61c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
    )
}

pub(crate) fn first_lines(text: &str) -> String {
    let mut lines = text.lines().map(str::trim);
    let first = lines.next().unwrap_or_default();
    let first = first.strip_prefix("error: ").unwrap_or(first);
    match lines.next().and_then(|line| line.strip_prefix("--> ")) {
        Some(place) => format!("{first} at {place}"),
        None => first.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Escaped, first_lines};

    #[test]
    fn escaped_replaces_control_and_direction_characters() {
        let text = Escaped("a\u{1b}\u{202e}b\n\u{e9}").to_string();
        assert_eq!(text, "a\\u{1b}\\u{202e}b\\n\u{e9}");
    }

    #[test]
    fn first_lines_joins_the_message_and_the_place() {
        let report = "error: bad token\n --> /tmp/a.usda:5:5\n  |\n5 | x";
        assert_eq!(first_lines(report), "bad token at /tmp/a.usda:5:5");
        assert_eq!(first_lines("plain"), "plain");
        assert_eq!(first_lines(""), "");
    }
}
