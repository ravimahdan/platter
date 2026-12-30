//! Threads and locks that keep the app going when something goes wrong.

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// Lock, also when another thread panicked while it held the lock.
///
/// Every value behind a mutex in this app is valid after each single change
/// (a list that was pushed to, a slot that was filled), so what such a thread
/// leaves behind can still be used. Without this one failed background task
/// would take the window down with it.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Start a named thread. `false` if the system has no room for another one;
/// the work is then not done, and the caller can say so.
#[must_use = "the work is not done if no thread could be started"]
pub fn spawn(name: &str, f: impl FnOnce() + Send + 'static) -> bool {
    spawn_deep(name, 2 << 20, f)
}

/// The same with more room for recursion. The memory is only reserved, and
/// used no more than a thread needs.
#[must_use = "the work is not done if no thread could be started"]
pub fn spawn_deep(name: &str, stack: usize, f: impl FnOnce() + Send + 'static) -> bool {
    let started = std::thread::Builder::new().name(name.into()).stack_size(stack).spawn(f);
    if let Err(e) = &started {
        log::error!("thread {name} could not be started: {e}");
    }
    started.is_ok()
}

/// Wait for something to do, and take it.
pub fn next<S, T>(q: &(Mutex<S>, Condvar), mut pick: impl FnMut(&mut S) -> Option<T>) -> T {
    let mut g = lock(&q.0);
    loop {
        if let Some(t) = pick(&mut g) {
            return t;
        }
        g = q.1.wait(g).unwrap_or_else(PoisonError::into_inner);
    }
}

/// Read a file that may be damaged on purpose with code that others wrote.
/// Such code can panic; that must cost this one file, and not the thread that
/// has many more to read.
pub fn shielded<T>(what: &str, f: impl FnOnce() -> T) -> Option<T> {
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    r.inspect_err(|_| log::error!("{what}: a file could not be read")).ok()
}

/// Do something that may hang, such as looking at a server that is gone, but
/// wait only so long for the answer.
pub fn within<T: Send + 'static>(limit: std::time::Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    if !spawn("within", move || drop(tx.send(f()))) {
        return None;
    }
    rx.recv_timeout(limit).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_panic_costs_one_file() {
        assert_eq!([1, 0, 2].map(|n| shielded("test", || 10 / std::hint::black_box(n))), [Some(10), None, Some(5)]);
    }

    #[test]
    fn a_lock_survives_a_panic_in_another_thread() {
        let m = Arc::new(Mutex::new(vec![1]));
        let n = m.clone();
        let r = std::thread::spawn(move || {
            let mut g = n.lock().unwrap();
            g.push(2);
            panic!("on purpose");
        })
        .join();
        assert!(r.is_err() && m.is_poisoned());
        assert_eq!(*lock(&m), [1, 2]);
    }

    #[test]
    fn waits_no_longer_than_allowed() {
        use std::time::Duration;
        assert_eq!(within(Duration::from_secs(5), || 7), Some(7));
        assert_eq!(within(Duration::from_millis(20), || std::thread::sleep(Duration::from_millis(400))), None);
    }

    #[test]
    fn a_thread_that_cannot_start_is_reported() {
        // More than any address space has.
        assert!(!spawn_deep("too-big", usize::MAX / 4, || ()));
        assert!(spawn("fine", || ()));
    }
}
