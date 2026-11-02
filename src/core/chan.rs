//! A small unbounded MPSC channel: `Mutex<VecDeque>` + `Condvar`.
//!
//! Same names and semantics as the subset of `std::sync::mpsc` the terminal uses (`channel`,
//! `Sender::send`, `Receiver::{recv, try_recv, recv_timeout}`; the error types are re-exports
//! of `std`'s), so that switching is a change of one `use` line (`platform/pty.rs`). It exists for binary size: `std::sync::mpsc` is the
//! `mpmc` implementation with its three queue flavours (array, list, zero-capacity), the
//! waker and the context machinery, and instantiating it for `Vec<u8>` adds ~25 KB to
//! `rterm.exe`; this one adds about a tenth of that. The read-loop thread sends whole
//! chunks, so the lock is taken once per chunk and is never contended in a hot loop.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

// The error types are `std`'s own (plain enums and a one-field struct, no code to speak of), so
// code that already names `std::sync::mpsc::TryRecvError` and friends keeps compiling.
pub use std::sync::mpsc::{RecvError, RecvTimeoutError, SendError, TryRecvError};

struct State<T> {
    queue: VecDeque<T>,
    senders: usize,
    receiver_alive: bool,
}

struct Shared<T> {
    state: Mutex<State<T>>,
    ready: Condvar,
    /// Signalled when a value leaves a bounded queue (or the receiver goes away).
    space: Condvar,
    /// Most values the queue holds before `send` waits (`usize::MAX`: unbounded).
    capacity: usize,
}

impl<T> Shared<T> {
    /// The queue holds plain data, so a panic in another holder cannot leave it inconsistent:
    /// a poisoned lock is simply taken over.
    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Creates an unbounded channel.
pub fn channel<T>() -> (Sender<T>, Receiver<T>) {
    bounded(usize::MAX)
}

/// Creates a channel that holds at most `capacity` values (at least one): `send` waits for room,
/// which is how a fast producer is slowed down to the pace of its consumer.
pub fn bounded<T>(capacity: usize) -> (Sender<T>, Receiver<T>) {
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            queue: VecDeque::new(),
            senders: 1,
            receiver_alive: true,
        }),
        ready: Condvar::new(),
        space: Condvar::new(),
        capacity: capacity.max(1),
    });
    (Sender(Arc::clone(&shared)), Receiver(shared))
}

/// Sending half. Cloning adds a sender; the receiver sees `Disconnected` when all are gone.
pub struct Sender<T>(Arc<Shared<T>>);

/// Receiving half.
pub struct Receiver<T>(Arc<Shared<T>>);

impl<T> Sender<T> {
    pub fn send(&self, value: T) -> Result<(), SendError<T>> {
        let mut state = self.0.lock();
        loop {
            if !state.receiver_alive {
                return Err(SendError(value));
            }
            if state.queue.len() < self.0.capacity {
                break;
            }
            state = self.0.space.wait(state).unwrap_or_else(|e| e.into_inner());
        }
        state.queue.push_back(value);
        drop(state);
        self.0.ready.notify_one();
        Ok(())
    }
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        self.0.lock().senders += 1;
        Sender(Arc::clone(&self.0))
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        state.senders -= 1;
        let last = state.senders == 0;
        drop(state);
        if last {
            self.0.ready.notify_all();
        }
    }
}

impl<T> Receiver<T> {
    /// A value was taken: wakes a sender waiting for room (only bounded queues ever wait).
    fn room(&self, _held: &State<T>) {
        if self.0.capacity != usize::MAX {
            self.0.space.notify_one();
        }
    }

    /// Stops taking values: what is queued is dropped and every later `send` fails at once
    /// instead of waiting for room, while the receiver can still wait for the senders to go
    /// (`recv_timeout` then ends with `Disconnected`).
    pub fn discard(&self) {
        let queue = {
            let mut state = self.0.lock();
            state.receiver_alive = false;
            std::mem::take(&mut state.queue)
        };
        self.0.space.notify_all();
        drop(queue);
    }

    pub fn try_recv(&self) -> Result<T, TryRecvError> {
        let mut state = self.0.lock();
        match state.queue.pop_front() {
            Some(value) => {
                self.room(&state);
                Ok(value)
            }
            None if state.senders == 0 => Err(TryRecvError::Disconnected),
            None => Err(TryRecvError::Empty),
        }
    }

    /// Blocks until a value arrives or every sender is gone (queued values come first).
    pub fn recv(&self) -> Result<T, RecvError> {
        let mut state = self.0.lock();
        loop {
            if let Some(value) = state.queue.pop_front() {
                self.room(&state);
                return Ok(value);
            }
            if state.senders == 0 {
                return Err(RecvError);
            }
            state = self.0.ready.wait(state).unwrap_or_else(|e| e.into_inner());
        }
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<T, RecvTimeoutError> {
        let deadline = Instant::now().checked_add(timeout);
        let mut state = self.0.lock();
        loop {
            if let Some(value) = state.queue.pop_front() {
                self.room(&state);
                return Ok(value);
            }
            if state.senders == 0 {
                return Err(RecvTimeoutError::Disconnected);
            }
            let left = match deadline {
                Some(deadline) => deadline.saturating_duration_since(Instant::now()),
                None => Duration::from_secs(3600),
            };
            if left.is_zero() {
                return Err(RecvTimeoutError::Timeout);
            }
            state = self
                .0
                .ready
                .wait_timeout(state, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        // Drop what is queued now rather than whenever the last sender goes away.
        let queue = {
            let mut state = self.0.lock();
            state.receiver_alive = false;
            std::mem::take(&mut state.queue)
        };
        self.0.space.notify_all();
        drop(queue);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn values_arrive_in_order() {
        let (tx, rx) = channel();
        for i in 0..100u32 {
            tx.send(i).unwrap();
        }
        for i in 0..100u32 {
            assert_eq!(rx.try_recv(), Ok(i));
        }
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
    }

    #[test]
    fn queued_values_outlive_the_last_sender() {
        let (tx, rx) = channel();
        tx.send(1u8).unwrap();
        tx.send(2).unwrap();
        drop(tx);
        assert_eq!(rx.try_recv(), Ok(1));
        assert_eq!(rx.recv(), Ok(2));
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
        assert_eq!(rx.recv(), Err(RecvError));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)),
            Err(RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn send_fails_once_the_receiver_is_gone_and_returns_the_value() {
        let (tx, rx) = channel();
        tx.send(vec![1u8]).unwrap();
        drop(rx);
        assert_eq!(tx.send(vec![2]), Err(SendError(vec![2])));
    }

    #[test]
    fn recv_timeout_times_out_and_then_still_works() {
        let (tx, rx) = channel::<u8>();
        let started = Instant::now();
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(30)),
            Err(RecvTimeoutError::Timeout)
        );
        assert!(started.elapsed() >= Duration::from_millis(30));
        assert_eq!(
            rx.recv_timeout(Duration::ZERO),
            Err(RecvTimeoutError::Timeout)
        );
        tx.send(9).unwrap();
        assert_eq!(rx.recv_timeout(Duration::from_millis(30)), Ok(9));
        // A huge timeout must not overflow the deadline.
        tx.send(10).unwrap();
        assert_eq!(rx.recv_timeout(Duration::MAX), Ok(10));
    }

    #[test]
    fn recv_blocks_until_a_sender_on_another_thread_sends() {
        let (tx, rx) = channel();
        let worker = thread::spawn(move || {
            for i in 0..1000u32 {
                tx.send(i).unwrap();
            }
        });
        let mut next = 0;
        while let Ok(v) = rx.recv() {
            assert_eq!(v, next);
            next += 1;
        }
        assert_eq!(next, 1000);
        worker.join().unwrap();
    }

    #[test]
    fn recv_timeout_wakes_when_the_last_sender_drops() {
        let (tx, rx) = channel::<u8>();
        let worker = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            drop(tx);
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)),
            Err(RecvTimeoutError::Disconnected)
        );
        worker.join().unwrap();
    }

    #[test]
    fn cloned_senders_keep_the_channel_open() {
        let (tx, rx) = channel();
        let tx2 = tx.clone();
        drop(tx);
        assert_eq!(rx.try_recv(), Err(TryRecvError::Empty));
        tx2.send('x').unwrap();
        drop(tx2);
        assert_eq!(rx.try_recv(), Ok('x'));
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[test]
    fn dropping_the_receiver_drops_the_queue() {
        let marker = Arc::new(());
        let (tx, rx) = channel();
        tx.send(Arc::clone(&marker)).unwrap();
        assert_eq!(Arc::strong_count(&marker), 2);
        drop(rx);
        assert_eq!(Arc::strong_count(&marker), 1);
    }

    #[test]
    fn many_producers_one_consumer() {
        let (tx, rx) = channel();
        let workers: Vec<_> = (0..4u32)
            .map(|id| {
                let tx = tx.clone();
                thread::spawn(move || {
                    for i in 0..500u32 {
                        tx.send(id * 1000 + i).unwrap();
                    }
                })
            })
            .collect();
        drop(tx);
        let mut seen = vec![0u32; 4];
        while let Ok(v) = rx.recv() {
            let (id, i) = ((v / 1000) as usize, v % 1000);
            assert_eq!(i, seen[id], "per-sender order");
            seen[id] += 1;
        }
        assert_eq!(seen, [500; 4]);
        for w in workers {
            w.join().unwrap();
        }
    }

    #[test]
    fn a_bounded_sender_waits_for_room_and_keeps_the_order() {
        let (tx, rx) = bounded(2);
        let producer = thread::spawn(move || {
            for i in 0..1000u32 {
                tx.send(i).unwrap();
            }
        });
        // The producer cannot be ahead by more than the capacity.
        thread::sleep(Duration::from_millis(30));
        assert!(rx.0.lock().queue.len() <= 2);
        for i in 0..1000u32 {
            assert_eq!(rx.recv(), Ok(i));
        }
        producer.join().unwrap();
        assert_eq!(rx.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[test]
    fn a_bounded_sender_waiting_for_room_is_freed_when_the_receiver_goes_away() {
        let (tx, rx) = bounded(1);
        tx.send(1u8).unwrap();
        let blocked = thread::spawn(move || tx.send(2));
        thread::sleep(Duration::from_millis(30));
        drop(rx);
        assert_eq!(blocked.join().unwrap(), Err(SendError(2)));
    }

    #[test]
    fn a_bounded_queue_of_capacity_zero_still_holds_one_value() {
        let (tx, rx) = bounded(0);
        tx.send(7u8).unwrap();
        assert_eq!(rx.try_recv(), Ok(7));
    }

    #[test]
    fn a_discarded_receiver_frees_the_sender_and_still_sees_it_end() {
        let (tx, rx) = bounded(1);
        tx.send(1u8).unwrap();
        let blocked = thread::spawn(move || (tx.send(2), tx));
        thread::sleep(Duration::from_millis(30));
        rx.discard();
        let (result, tx) = blocked.join().unwrap();
        assert_eq!(result, Err(SendError(2)));
        assert_eq!(tx.send(3), Err(SendError(3)));
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(20)),
            Err(RecvTimeoutError::Timeout)
        );
        drop(tx);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(5)),
            Err(RecvTimeoutError::Disconnected)
        );
    }
}
