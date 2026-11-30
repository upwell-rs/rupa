//! A watchdog for cases that wait on locks.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

/// How long a lock case may take before it is treated as hung.
pub const LOCK_DEADLINE: Duration = Duration::from_secs(30);

/// Ends the test process if it is still alive after the deadline.
///
/// A lock that is never released blocks the waiting thread (or the whole
/// runtime) forever, where no assertion can fire; nextest would only kill
/// the test after its own, much longer, timeout. The watchdog exits the
/// process instead. Nextest runs each test in its own process, so only the
/// hung test fails. Dropping the deadline stops the watchdog.
#[derive(Debug)]
pub struct Deadline {
    stop: Option<Sender<()>>,
    watchdog: Option<JoinHandle<()>>,
}

impl Deadline {
    /// Starts a watchdog for `case`, firing after `after`.
    pub fn new(case: &'static str, after: Duration) -> Self {
        let (stop, stopped) = mpsc::channel();
        let watchdog = std::thread::Builder::new()
            .name(format!("deadline {case}"))
            .spawn(move || {
                if let Err(RecvTimeoutError::Timeout) = stopped.recv_timeout(after) {
                    eprintln!("conformance {case}: still waiting after {after:?}, a lock was never released");
                    std::process::exit(101);
                }
            })
            .expect("the watchdog thread starts");

        Self {
            stop: Some(stop),
            watchdog: Some(watchdog),
        }
    }
}

impl Drop for Deadline {
    fn drop(&mut self) {
        drop(self.stop.take());

        if let Some(watchdog) = self.watchdog.take() {
            // A watchdog that panicked has nothing left to report.
            let _ = watchdog.join();
        }
    }
}
