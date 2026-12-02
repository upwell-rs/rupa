use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::*;

/// Runs `scenario` on its own thread and fails the test if it has not
/// finished within a minute, so a deadlock fails instead of hanging.
fn within_a_minute(scenario: impl FnOnce() + Send + 'static) {
    let (done, finished) = mpsc::channel();
    let runner = thread::spawn(move || {
        scenario();
        let _ = done.send(());
    });

    match finished.recv_timeout(Duration::from_secs(60)) {
        Ok(()) => runner.join().expect("the scenario ran"),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            runner.join().expect("the scenario panicked");
        }
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("the scenario deadlocked"),
    }
}

/// Spins until `condition` holds; it is set by another thread that is not
/// waiting for this one.
fn until(condition: impl Fn() -> bool) {
    while !condition() {
        thread::yield_now();
    }
}

#[test]
fn a_statement_is_busy_until_the_reading_drops() {
    let gate = Gate::new();

    let before = gate.statement().map(drop);
    let reading = gate.read().expect("no result is open yet");
    let during = gate.statement().map(drop);
    let second = gate.read().map(drop);

    assert_eq!(before, Ok(()));
    assert_eq!(during, Err(TxError::Busy));
    assert_eq!(second, Err(TxError::Busy), "a second result cannot open");
    assert!(gate.is_reading());
    assert_eq!(gate.running(), 0, "a refused statement stops counting");

    drop(reading);

    assert_eq!(gate.statement().map(drop), Ok(()));
    assert!(!gate.is_reading());
}

#[test]
fn running_statements_count_until_their_guards_drop() {
    let gate = Gate::new();
    let lock = Mutex::new(0);

    let first = gate.statement().expect("idle");
    let second = gate
        .statement()
        .expect("idle")
        .hold(lock.lock().expect("free"));

    assert_eq!(gate.running(), 2);
    assert_eq!(**second, 0, "it dereferences to the connection");

    drop(second);

    assert!(lock.try_lock().is_ok(), "the connection is released");
    assert_eq!(gate.running(), 1);

    drop(first);

    assert_eq!(gate.running(), 0);
}

/// A statement that passed its check and waits for the connection's lock
/// finishes before a cursor opened meanwhile takes the lock; a statement
/// that comes after the cursor entered fails at once, while the cursor is
/// still waiting.
#[test]
fn a_cursor_waits_for_a_statement_that_passed_its_check() {
    within_a_minute(|| {
        let gate = Gate::new();
        let conn = Mutex::new(Vec::new());
        let (checked, passed) = mpsc::channel();

        thread::scope(|s| {
            let held = conn.lock().expect("free");
            let statement = s.spawn(|| {
                let running = gate.statement().expect("no result is open");

                checked.send(()).expect("the test waits");

                running
                    .hold(conn.lock().expect("unpoisoned"))
                    .push("statement");
            });

            passed.recv().expect("the statement passed its check");

            let cursor = s.spawn(|| {
                let _reading = gate.read().expect("no result is open");

                gate.wait_idle();
                conn.lock().expect("unpoisoned").push("cursor");
            });

            until(|| gate.is_reading());

            assert_eq!(
                gate.statement().map(drop),
                Err(TxError::Busy),
                "a later statement fails at once"
            );

            drop(held);
            statement.join().expect("the statement ran");
            cursor.join().expect("the cursor ran");
        });

        assert_eq!(
            conn.into_inner().expect("unpoisoned"),
            ["statement", "cursor"]
        );
    });
}

/// The race of a check made before waiting for the lock: the thread that
/// holds an open result waits for another thread's statement. The
/// statement sees the result open and fails, so neither waits forever.
#[test]
fn a_reader_waiting_for_a_statement_does_not_deadlock() {
    within_a_minute(|| {
        let gate = &Gate::new();
        let (start, started) = mpsc::channel();
        let (answer, answered) = mpsc::channel();

        thread::scope(|s| {
            s.spawn(move || {
                started.recv().expect("the reader starts it");
                answer
                    .send(gate.statement().map(drop))
                    .expect("the reader waits");
            });

            let _reading = gate.read().expect("no result is open");

            gate.wait_idle();
            start.send(()).expect("the statement thread waits");

            assert_eq!(answered.recv().expect("an answer"), Err(TxError::Busy));
        });
    });
}

#[cfg(feature = "async")]
mod asynchronous {
    use std::pin::pin;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::task::{Context, Poll, Wake, Waker};

    use super::*;

    /// A waker that records being woken.
    #[derive(Default)]
    struct Flag(AtomicBool);

    impl Wake for Flag {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn idle_resolves_once_the_last_running_statement_finishes() {
        let gate = Gate::new();
        let flag = Arc::new(Flag::default());
        let waker = Waker::from(Arc::clone(&flag));
        let mut cx = Context::from_waker(&waker);

        let first = gate.statement().expect("idle");
        let second = gate.statement().expect("idle");
        let reading = gate.read().expect("no result is open");
        let mut idle = pin!(gate.idle());

        assert_eq!(idle.as_mut().poll(&mut cx), Poll::Pending);
        assert_eq!(gate.statement().map(drop), Err(TxError::Busy));

        drop(first);

        assert!(!flag.0.load(Ordering::SeqCst), "one still runs");

        drop(second);

        assert!(flag.0.load(Ordering::SeqCst), "the last one wakes it");
        assert_eq!(idle.as_mut().poll(&mut cx), Poll::Ready(()));

        drop(reading);
    }

    #[test]
    fn idle_is_ready_at_once_with_nothing_running() {
        let gate = Gate::new();
        let waker = Waker::noop();
        let mut cx = Context::from_waker(waker);
        let _reading = gate.read().expect("no result is open");

        assert_eq!(pin!(gate.idle()).poll(&mut cx), Poll::Ready(()));
    }
}
