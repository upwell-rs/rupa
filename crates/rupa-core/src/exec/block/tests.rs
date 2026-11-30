use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

/// Pending until another thread sets `ready` and wakes it.
struct Signal {
    ready: Arc<AtomicBool>,
    started: bool,
}

impl Future for Signal {
    type Output = u8;

    fn poll(mut self: std::pin::Pin<&mut Self>, context: &mut Context<'_>) -> Poll<u8> {
        if self.ready.load(Ordering::Acquire) {
            return Poll::Ready(7);
        }

        if !self.started {
            let ready = Arc::clone(&self.ready);
            let waker = context.waker().clone();

            self.started = true;
            thread::spawn(move || {
                ready.store(true, Ordering::Release);
                waker.wake();
            });
        }

        Poll::Pending
    }
}

#[test]
fn a_ready_future_completes_at_once() {
    assert_eq!(block_in_place(async { 3 }), 3);
}

#[test]
fn a_pending_future_completes_once_woken_from_another_thread() {
    let ready = Arc::new(AtomicBool::new(false));
    let signal = Signal {
        ready: Arc::clone(&ready),
        started: false,
    };

    let output = block_in_place(signal);

    assert_eq!(output, 7);
    assert!(ready.load(Ordering::Acquire));
}
