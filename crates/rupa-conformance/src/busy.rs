//! The busy contract of streamed results across threads, on a sync
//! connection a test pauses inside the database: a stream waits for the
//! statements that passed their busy check before it opened, a statement
//! that comes later fails with `Busy` at once, and a thread holding a
//! stream can wait for another thread's statement without deadlocking.

use std::fmt::Debug;
use std::sync::mpsc;
use std::thread;

use rupa::core::tx::Gate;
use rupa::prelude::*;
use rupa::sync::Portal;

use crate::deadline::{Deadline, LOCK_DEADLINE};
use crate::fixture::{NewNote, Note};

/// A statement the database holds, with the executor's connection locked,
/// until the test releases it.
pub trait SyncPause<E>: Sync {
    /// Takes, on another connection, the lock the statement will wait for.
    fn hold(&self);

    /// Runs, on its own thread, a statement on `exec` that waits inside the
    /// database until [`release`](Self::release).
    fn statement(&self, exec: &E);

    /// Returns once that statement waits inside the database.
    fn wait_until_paused(&self);

    /// Lets the statement finish.
    fn release(&self);
}

/// Spins until `condition` holds; another thread that does not wait for
/// this one makes it hold.
fn until(condition: impl Fn() -> bool) {
    while !condition() {
        thread::yield_now();
    }
}

fn notes() -> Query<impl Iterator<Item = Note>> {
    select::<Note>().order_by(Note::ID.asc()).streamed()
}

/// What the thread holding the stream saw: the answer of the statement it
/// waited for, a later statement's answer, and how many notes it read.
struct Reader<E> {
    waited_for: Result<u64, E>,
    later: Result<(), E>,
    read: usize,
}

/// Runs the busy contract on `exec`, whose `gate` its statements and
/// streams share, with `pause` holding a statement inside the database.
/// `is_busy` says whether an error is the driver's `TxError::Busy`.
///
/// Two notes are inserted first, so the stream is still open after its
/// first row.
///
/// 1. `pause` holds a statement, P, with the connection locked.
/// 2. Another thread's insert, W, passes its busy check and waits for the
///    connection.
/// 3. A third thread opens a stream, which waits for P and W.
/// 4. A statement started now fails at once, though P still runs.
/// 5. Released, P and W finish, then the stream reads, W's note included.
///    Its thread then waits for W's answer (it holds the stream: had W
///    waited for the stream, this would deadlock) and starts another
///    statement on another thread, which fails at once.
///
/// The test sees W counted, not past its check: on a scheduler pause
/// between the two, the stream enters first and W fails with `Busy`,
/// which the contract allows too. Such a round is run again, up to
/// three times; W must pass its check in one of them. (With a check
/// repeated after the connection's lock instead, W failed in every round.)
/// A deadlock ends the test process after [`LOCK_DEADLINE`].
pub fn busy_sync<E, P>(exec: &E, gate: &Gate, pause: &P, is_busy: impl Fn(&E::Error) -> bool)
where
    E: Portal + Sync,
    E::Error: Debug + Send,
    P: SyncPause<E>,
{
    let _deadline = Deadline::new("busy_sync", LOCK_DEADLINE);
    let passed = (0..ROUNDS).any(|_| round(exec, gate, pause, &is_busy));

    assert!(
        passed,
        "the statement that passed its busy check failed with Busy in every round"
    );
}

/// How many times [`busy_sync`] runs its round before W must have passed
/// its check.
const ROUNDS: usize = 3;

/// One round of [`busy_sync`]: whether W passed its check, after asserting
/// the rest of the contract either way.
fn round<E, P>(exec: &E, gate: &Gate, pause: &P, is_busy: &impl Fn(&E::Error) -> bool) -> bool
where
    E: Portal + Sync,
    E::Error: Debug + Send,
    P: SyncPause<E>,
{
    let (answer, answered) = mpsc::channel();

    for title in ["first", "second"] {
        let note = NewNote {
            title: title.into(),
            pinned: false,
        };

        insert::<Note>()
            .values(&note)
            .affected()
            .execute(exec)
            .expect("inserted");
    }

    let before = select::<Note>().all().execute(exec).expect("counted").len();

    pause.hold();

    let (refused, reader) = thread::scope(|s| {
        let paused = s.spawn(|| pause.statement(exec));

        pause.wait_until_paused();

        let writer = s.spawn(move || {
            let note = NewNote {
                title: "waiting".into(),
                pinned: false,
            };

            answer
                .send(insert::<Note>().values(&note).affected().execute(exec))
                .expect("the reader waits for the answer");
        });

        until(|| gate.running() == 2);

        let reader = s.spawn(move || {
            let mut open = notes().execute(&exec);
            let first = open.next();
            let waited_for = answered
                .recv_timeout(LOCK_DEADLINE)
                .expect("the statement answers while the stream is open");
            let later = thread::scope(|s| {
                s.spawn(|| select::<Note>().all().execute(exec).map(drop))
                    .join()
                    .expect("the later statement ran")
            });
            let read = usize::from(first.is_some_and(|note| note.is_ok())) + open.count();

            Reader {
                waited_for,
                later,
                read,
            }
        });

        until(|| gate.is_reading());

        let refused = select::<Note>().all().execute(exec).map(drop);

        pause.release();
        paused.join().expect("the paused statement ran");
        writer.join().expect("the waiting statement ran");

        (refused, reader.join().expect("the stream was read"))
    });

    assert!(
        refused.as_ref().is_err_and(is_busy),
        "a statement after the stream entered fails at once: {refused:?}"
    );
    assert!(
        reader.later.as_ref().is_err_and(is_busy),
        "another thread's statement fails while the stream is open: {:?}",
        reader.later
    );

    match reader.waited_for {
        Ok(inserted) => {
            assert_eq!(inserted, 1);
            assert_eq!(
                reader.read,
                before + 1,
                "the statement that passed its check finished before the stream read"
            );

            true
        }
        Err(e) => {
            assert!(is_busy(&e), "{e:?}");
            assert_eq!(reader.read, before);

            false
        }
    }
}
