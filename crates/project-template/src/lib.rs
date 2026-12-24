//! Placeholder library of the Rust project template.
//!
//! A new project replaces this crate with its own.
//!
//! # Features
//!
//! This crate has no Cargo features.

/// Counts the words of `text`, which any run of whitespace separates.
///
/// # Examples
///
/// ```
/// assert_eq!(project_template::count_words("one  two"), 2);
/// ```
#[must_use]
pub fn count_words(text: &str) -> usize {
    text.split_whitespace().count()
}

#[cfg(test)]
mod tests {
    use super::count_words;

    #[test]
    fn count_words_ignores_surrounding_and_repeated_whitespace() {
        assert_eq!(count_words(""), 0);
        assert_eq!(count_words(" \t\n"), 0);
        assert_eq!(count_words("  one \t two\nthree  "), 3);
    }
}
