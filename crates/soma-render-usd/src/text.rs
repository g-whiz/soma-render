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

const MAX_QUOTED_BYTES: usize = 1024;
const MAX_TEXT_BYTES: usize = 4096;

pub(crate) struct Short<'a>(pub(crate) &'a str);

impl Short<'_> {
    fn write_rest(&self, kept: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if kept.len() < self.0.len() {
            write!(f, "... ({} bytes)", self.0.len())?;
        }
        Ok(())
    }
}

impl fmt::Display for Short<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kept = start(self.0, MAX_QUOTED_BYTES);
        f.write_str(kept)?;
        self.write_rest(kept, f)
    }
}

impl fmt::Debug for Short<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kept = start(self.0, MAX_QUOTED_BYTES);
        write!(f, "{kept:?}")?;
        self.write_rest(kept, f)
    }
}

pub(crate) fn name_list(names: &[String]) -> String {
    let names: Vec<_> = names.iter().map(|name| Short(name).to_string()).collect();
    names.join(", ")
}

pub(crate) fn bounded(text: impl Into<String>) -> String {
    let text = text.into();
    if text.len() <= MAX_TEXT_BYTES {
        return text;
    }
    format!("{}...", start(&text, MAX_TEXT_BYTES - 3))
}

fn start(text: &str, length: usize) -> &str {
    &text[..text.floor_char_boundary(length)]
}

pub(crate) fn first_line(text: &str) -> &str {
    let line = text.lines().next().unwrap_or_default().trim();
    line.strip_prefix("error: ").unwrap_or(line)
}

pub(crate) fn first_lines(text: &str) -> String {
    let first = first_line(text);
    let second = text.lines().nth(1).map(str::trim);
    match second.and_then(|line| line.strip_prefix("--> ")) {
        Some(place) => format!("{first} at {place}"),
        None => first.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::{Escaped, MAX_TEXT_BYTES, Short, bounded, first_lines};

    #[test]
    fn escaped_replaces_control_and_direction_characters() {
        let text = Escaped("a\u{1b}\u{202e}b\n\u{e9}").to_string();
        assert_eq!(text, "a\\u{1b}\\u{202e}b\\n\u{e9}");
    }

    #[test]
    fn long_text_is_cut_between_characters() {
        let long = "\u{e9}".repeat(5000);
        assert_eq!(bounded("plain"), "plain");
        let text = bounded(long.as_str());
        assert!(text.len() <= MAX_TEXT_BYTES, "{}", text.len());
        assert!(text.ends_with("\u{e9}..."));

        assert_eq!(format!("{} {:?}", Short("a"), Short("b")), "a \"b\"");
        let odd = format!("a{long}");
        for text in [format!("{}", Short(&odd)), format!("{:?}", Short(&odd))] {
            assert!(text.len() < 1100, "{}", text.len());
            assert!(text.ends_with("... (10001 bytes)"), "{text}");
        }
    }

    #[test]
    fn first_lines_joins_the_message_and_the_place() {
        let report = "error: bad token\n --> /tmp/a.usda:5:5\n  |\n5 | x";
        assert_eq!(first_lines(report), "bad token at /tmp/a.usda:5:5");
        assert_eq!(first_lines("plain"), "plain");
        assert_eq!(first_lines(""), "");
    }
}
