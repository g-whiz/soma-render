use std::io::{self, Write};
use std::time::Duration;

const LINE_INTERVAL: Duration = Duration::from_secs(10);
const REDRAW_INTERVAL: Duration = Duration::from_millis(100);
const CLEAR_LINE: &str = "\r\x1b[K";

pub(crate) struct ProgressOutput<W> {
    output: W,
    is_terminal: bool,
    total: u32,
    shown_at: Duration,
}

impl<W: Write> ProgressOutput<W> {
    pub(crate) fn new(output: W, is_terminal: bool, total: u32) -> Self {
        Self {
            output,
            is_terminal,
            total,
            shown_at: Duration::ZERO,
        }
    }

    pub(crate) fn start(&mut self) -> io::Result<()> {
        if self.is_terminal {
            self.draw(0, Duration::ZERO)?;
        }
        Ok(())
    }

    pub(crate) fn update(&mut self, samples: u32, elapsed: Duration) -> io::Result<()> {
        let interval = if self.is_terminal {
            REDRAW_INTERVAL
        } else {
            LINE_INTERVAL
        };
        if elapsed < self.shown_at + interval {
            return Ok(());
        }
        self.shown_at = elapsed;
        if self.is_terminal {
            self.draw(samples, elapsed)
        } else {
            let text = progress_text(samples, self.total, elapsed);
            writeln!(self.output, "{text}")
        }
    }

    pub(crate) fn finish(&mut self, samples: u32, elapsed: Duration) -> io::Result<()> {
        if self.is_terminal {
            self.draw(samples, elapsed)?;
            writeln!(self.output)?;
        }
        Ok(())
    }

    fn draw(&mut self, samples: u32, elapsed: Duration) -> io::Result<()> {
        let text = progress_text(samples, self.total, elapsed);
        write!(self.output, "{CLEAR_LINE}{text}")?;
        self.output.flush()
    }
}

fn progress_text(samples: u32, total: u32, elapsed: Duration) -> String {
    let counts = format!("{samples} of {total} samples, {}", duration_text(elapsed));
    if samples == 0 || samples >= total {
        return counts;
    }
    let left = elapsed.mul_f64(f64::from(total - samples) / f64::from(samples));
    format!("{counts}, about {} left", duration_text(left))
}

fn duration_text(duration: Duration) -> String {
    let seconds = duration.as_secs();
    let [hours, minutes] = [seconds / 3600, seconds / 60 % 60];
    match (hours, minutes) {
        (0, 0) => format!("{seconds} s"),
        (0, _) => format!("{minutes} min {} s", seconds % 60),
        _ => format!("{hours} h {minutes} min"),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{ProgressOutput, duration_text, progress_text};

    fn shown(is_terminal: bool) -> String {
        let mut bytes = Vec::new();
        let mut output = ProgressOutput::new(&mut bytes, is_terminal, 40);
        output.start().unwrap();
        for samples in 1..=40 {
            let elapsed = Duration::from_millis(700) * samples;
            output.update(samples, elapsed).unwrap();
            output.update(samples, elapsed).unwrap();
        }
        output.finish(40, Duration::from_secs(28)).unwrap();
        String::from_utf8(bytes).unwrap()
    }

    #[test]
    fn a_file_gets_a_line_at_most_every_ten_seconds() {
        assert_eq!(
            shown(false),
            "15 of 40 samples, 10 s, about 17 s left\n30 of 40 samples, 21 s, about 7 s left\n"
        );
    }

    #[test]
    fn a_terminal_gets_one_line_that_changes() {
        let text = shown(true);
        let lines: Vec<&str> = text.split("\r\x1b[K").collect();
        assert_eq!(lines.len(), 43);
        assert_eq!(lines[1], "0 of 40 samples, 0 s");
        assert_eq!(lines[2], "1 of 40 samples, 0 s, about 27 s left");
        assert_eq!(lines[42], "40 of 40 samples, 28 s\n");
        assert_eq!(text.matches('\n').count(), 1);
    }

    #[test]
    fn progress_text_has_an_estimate_only_between_the_first_and_the_last_sample() {
        let minute = Duration::from_secs(60);
        assert_eq!(progress_text(0, 4, minute), "0 of 4 samples, 1 min 0 s");
        assert_eq!(
            progress_text(1, 4, minute),
            "1 of 4 samples, 1 min 0 s, about 3 min 0 s left"
        );
        assert_eq!(progress_text(4, 4, minute), "4 of 4 samples, 1 min 0 s");
        let long = progress_text(1, u32::MAX, Duration::from_secs(1 << 20));
        assert!(long.contains(" h "), "{long}");
    }

    #[test]
    fn duration_text_has_two_units_at_most() {
        for (seconds, text) in [
            (0, "0 s"),
            (59, "59 s"),
            (60, "1 min 0 s"),
            (3599, "59 min 59 s"),
            (3600, "1 h 0 min"),
            (360_059, "100 h 0 min"),
        ] {
            assert_eq!(duration_text(Duration::from_secs(seconds)), text);
        }
    }
}
