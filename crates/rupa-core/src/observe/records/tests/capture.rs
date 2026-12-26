//! A small `log` logger that keeps what each thread is told.

use std::cell::RefCell;
use std::sync::Once;

use log::{Level, LevelFilter, Log, Metadata, Record};

/// A record as the logger got it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Logged {
    pub(super) level: Level,
    pub(super) target: String,
    pub(super) text: String,
}

thread_local! {
    static LOGGED: RefCell<Vec<Logged>> = RefCell::default();
}

/// The process's logger: it takes every record.
struct Logger;

impl Log for Logger {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &Record<'_>) {
        LOGGED.with_borrow_mut(|logged| {
            logged.push(Logged {
                level: record.level(),
                target: record.target().to_owned(),
                text: record.args().to_string(),
            });
        });
    }

    fn flush(&self) {}
}

/// Runs `run` and returns the records this thread wrote meanwhile.
pub(super) fn logged_during(run: impl FnOnce()) -> Vec<Logged> {
    static INSTALL: Once = Once::new();

    INSTALL.call_once(|| {
        log::set_logger(&Logger).expect("no other logger is installed");
        log::set_max_level(LevelFilter::Trace);
    });
    LOGGED.take();
    run();

    LOGGED.take()
}
