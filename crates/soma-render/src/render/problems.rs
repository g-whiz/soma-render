use std::fmt;

use crate::{Error, ErrorKind, Result};

const MAX_QUOTED_BYTES: usize = 1024;

pub(super) const MAX_PROBLEMS: usize = 100;

#[derive(Default)]
pub(super) struct ProblemList {
    pub(super) listed: Vec<String>,
    omitted: usize,
}

impl ProblemList {
    pub(super) fn add(&mut self, problem: fmt::Arguments<'_>) {
        if self.listed.len() < MAX_PROBLEMS {
            self.listed.push(problem.to_string());
        } else {
            self.omitted += 1;
        }
    }

    pub(super) fn append(&mut self, other: Self) {
        for problem in other.listed {
            self.add(format_args!("{problem}"));
        }
        self.omitted += other.omitted;
    }

    pub(super) fn check(
        &self,
        kind: ErrorKind,
        operation: &'static str,
        summary: &str,
    ) -> Result<()> {
        if self.listed.is_empty() {
            return Ok(());
        }
        let omitted = (self.omitted > 0).then(|| format!("and {} more", self.omitted));
        let lines: Vec<&str> = std::iter::once(summary)
            .chain(self.listed.iter().map(String::as_str))
            .chain(omitted.as_deref())
            .collect();
        Err(Error::new(kind, operation, lines.join("\n  ")))
    }
}

pub(super) struct Short<'a>(pub(super) &'a str);

impl fmt::Debug for Short<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(text) = self;
        let kept = &text[..text.floor_char_boundary(MAX_QUOTED_BYTES)];
        write!(f, "{kept:?}")?;
        if kept.len() < text.len() {
            write!(f, "... ({} bytes)", text.len())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::ProblemList;
    use crate::ErrorKind;

    #[test]
    fn append_counts_the_problems_that_neither_list_shows() {
        let list = |name: &str, count| {
            let mut list = ProblemList::default();
            for index in 0..count {
                list.add(format_args!("{name} {index}"));
            }
            list
        };
        let mut problems = list("first", 60);
        problems.append(list("second", 150));
        let error = problems.check(ErrorKind::InvalidValue, "test", "all");
        let error = error.unwrap_err().to_string();
        assert_eq!(error.lines().count(), 1 + 100 + 1);
        assert!(error.contains("first 59\n  second 0\n"), "{error}");
        assert!(error.ends_with("second 39\n  and 110 more"), "{error}");
    }
}
