//! Running a watcher again after it failed. A watcher that fails because of its surroundings (the sound server is gone,
//! inotify has no instance or watch to give) must not end the whole daemon: systemd would start it again every few
//! seconds, with every watcher starting from scratch.

use std::fmt::Display;
use std::time::Duration;

/// How long a failed watcher waits before it starts again.
pub const DELAY: Duration = Duration::from_secs(5);

/// Runs `attempt` again `delay` after each time it ends, saying why when it failed, and never returns itself. The
/// type is that of a watcher that can end, so that it sits beside those in `try_join!`.
pub async fn forever<E, F>(what: &str, delay: Duration, mut attempt: impl FnMut() -> F) -> Result<(), String>
where
    E: Display,
    F: Future<Output = Result<(), E>>,
{
    loop {
        if let Err(error) = attempt().await {
            eprintln!("dots-sessiond: {what}: {error}");
        }
        tokio::time::sleep(delay).await;
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use tokio::time::{Instant, timeout};

    use super::*;

    const DELAY: Duration = Duration::from_millis(20);

    #[tokio::test]
    async fn a_failing_attempt_is_run_again_and_the_task_does_not_end() {
        let attempts = Cell::new(0);
        let task = forever("test", DELAY, || {
            attempts.set(attempts.get() + 1);
            async { Err::<(), _>("it failed") }
        });
        assert!(timeout(Duration::from_millis(150), task).await.is_err());
        assert!(attempts.get() >= 3, "attempts: {}", attempts.get());
    }

    #[tokio::test]
    async fn an_attempt_that_ends_without_an_error_is_run_again_too() {
        let attempts = Cell::new(0);
        let task = forever("test", DELAY, || {
            attempts.set(attempts.get() + 1);
            async { Ok::<(), String>(()) }
        });
        assert!(timeout(Duration::from_millis(150), task).await.is_err());
        assert!(attempts.get() >= 3, "attempts: {}", attempts.get());
    }

    #[tokio::test]
    async fn the_attempts_are_a_delay_apart() {
        let starts = std::cell::RefCell::new(Vec::new());
        let task = forever("test", Duration::from_millis(60), || {
            starts.borrow_mut().push(Instant::now());
            async { Err::<(), _>("it failed") }
        });
        assert!(timeout(Duration::from_millis(250), task).await.is_err());
        let starts = starts.borrow();
        assert!(starts.len() >= 3 && starts.len() <= 5, "attempts: {}", starts.len());
        for pair in starts.windows(2) {
            assert!(pair[1] - pair[0] >= Duration::from_millis(60));
        }
    }

    #[tokio::test]
    async fn the_first_attempt_starts_at_once() {
        let started = Cell::new(false);
        let task = forever("test", Duration::from_secs(60), || {
            started.set(true);
            async { Err::<(), _>("it failed") }
        });
        assert!(timeout(Duration::from_millis(50), task).await.is_err());
        assert!(started.get());
    }
}
