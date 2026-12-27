use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(unix)]
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
#[cfg(unix)]
use std::time::Duration;

use soma_render::render::CancelToken;

pub(crate) const INTERRUPTED: u8 = 130;
#[cfg(unix)]
const LONGEST_CLEANUP: Duration = Duration::from_secs(2);

#[derive(Clone, Default)]
pub(crate) struct Interrupts {
    token: CancelToken,
    is_rendering: Arc<AtomicBool>,
}

#[derive(Debug, PartialEq, Eq)]
enum Reaction {
    Cancel,
    End,
}

impl Interrupts {
    pub(crate) fn token(&self) -> &CancelToken {
        &self.token
    }

    pub(crate) fn start_render(&self) {
        self.is_rendering.store(true, Ordering::Relaxed);
    }

    fn react(&self) -> Reaction {
        if self.is_rendering.load(Ordering::Relaxed) && !self.token.is_cancelled() {
            self.token.cancel();
            Reaction::Cancel
        } else {
            Reaction::End
        }
    }

    #[cfg(unix)]
    pub(crate) fn watch(&self) -> std::io::Result<()> {
        let (sender, registered) = mpsc::channel();
        let interrupts = self.clone();
        let thread = std::thread::Builder::new()
            .name("interrupts".to_owned())
            .spawn(move || interrupts.handle_signals(&sender))?;
        registered.recv().unwrap_or_else(|_| {
            let ended = |_| Err(std::io::Error::other("the thread for signals has ended"));
            thread.join().unwrap_or_else(ended)
        })
    }

    #[cfg(unix)]
    fn handle_signals(&self, registered: &Sender<std::io::Result<()>>) -> std::io::Result<()> {
        use signal_hook::consts::{SIGINT, SIGTERM};
        use signal_hook::iterator::Signals;

        let mut signals = Signals::new([SIGINT])?;
        if registered.send(signals.add_signal(SIGTERM)).is_err() {
            return Ok(());
        }
        for _ in signals.forever() {
            if self.react() == Reaction::End {
                wait_at_most(LONGEST_CLEANUP, soma_render::remove_temporary_files);
                signal_hook::low_level::exit(INTERRUPTED.into());
            }
        }
        Ok(())
    }

    #[cfg(not(unix))]
    pub(crate) fn watch(&self) -> std::io::Result<()> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "this system has no signals that the program handles",
        ))
    }
}

#[cfg(unix)]
fn wait_at_most(limit: Duration, work: impl FnOnce() + Send + 'static) -> bool {
    let (sender, finished) = mpsc::channel::<()>();
    let started = std::thread::Builder::new()
        .name("cleanup".to_owned())
        .spawn(move || {
            work();
            drop(sender);
        });
    started.is_ok() && finished.recv_timeout(limit) == Err(RecvTimeoutError::Disconnected)
}

#[cfg(test)]
mod tests {
    use super::{Interrupts, Reaction};

    #[test]
    fn only_the_first_interrupt_of_a_render_cancels_it() {
        let interrupts = Interrupts::default();
        assert_eq!(interrupts.react(), Reaction::End);
        assert!(!interrupts.token().is_cancelled());

        interrupts.clone().start_render();
        assert_eq!(interrupts.react(), Reaction::Cancel);
        assert!(interrupts.token().is_cancelled());
        assert_eq!(interrupts.react(), Reaction::End);
    }

    #[cfg(unix)]
    #[test]
    fn wait_at_most_does_not_wait_for_work_that_never_ends() {
        use std::sync::mpsc;
        use std::time::Duration;

        use super::wait_at_most;

        let (sender, receiver) = mpsc::channel();
        assert!(wait_at_most(Duration::from_secs(60), move || {
            sender.send(1).unwrap();
        }));
        assert_eq!(receiver.recv(), Ok(1));

        let (_sender, receiver) = mpsc::channel::<()>();
        let endless = move || assert!(receiver.recv().is_err());
        assert!(!wait_at_most(Duration::from_millis(20), endless));
    }
}
