//! How far an operation is, and the questions it asks on the way.
//!
//! An operation runs in a thread of its own. It only touches the atomics and
//! the two small locks here; the window reads them whenever it paints.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::core::sync::lock;

/// The part of the work an operation is at.
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    /// Finding out how much there is to do.
    Counting,
    Working,
    /// Waiting until a drive has really written everything.
    Flushing,
    /// Comparing copies with their originals, before these are removed.
    Checking,
    Done,
}

/// What two items with the same name are.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    File,
    Folder,
    Link,
}

/// One of the two items that want the same name.
#[derive(Clone, PartialEq, Debug)]
pub struct Side {
    pub path: PathBuf,
    pub kind: Kind,
    pub size: u64,
    pub modified: i64,
}

/// Two items want the same name.
#[derive(Clone, PartialEq, Debug)]
pub struct Clash {
    pub incoming: Side,
    pub existing: Side,
    /// "Skip" and "for all others too" only make sense if there are others.
    pub more: bool,
}

impl Clash {
    /// An answer "for all" only counts for clashes of the same sort: whoever
    /// merges folders has not agreed to replace files.
    pub fn sort(&self) -> ClashSort {
        match (self.incoming.kind, self.existing.kind) {
            (Kind::Folder, Kind::Folder) => ClashSort::Folders,
            (Kind::Folder, _) | (_, Kind::Folder) => ClashSort::Mixed,
            _ => ClashSort::Files,
        }
    }
}

/// Clashes that one answer can be given for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ClashSort {
    Folders,
    Files,
    Mixed,
}

/// What to do about a name that is taken.
#[derive(Clone, PartialEq, Debug)]
pub enum Choice {
    /// The old item goes to the Trash.
    Replace,
    KeepBoth,
    Skip,
    /// Put the contents of one folder into the other. Nothing in it is
    /// replaced without another question.
    Merge,
    /// Another name for the incoming item.
    Rename(String),
    Cancel,
}

/// What an operation has to know before it can go on.
#[derive(Clone, PartialEq, Debug)]
pub enum Question {
    Clash(Clash),
    /// An archive needs a password. `wrong`: the last one did not fit.
    Password {
        archive: PathBuf,
        wrong: bool,
    },
    /// What has been unpacked is far larger than the archive, which may be a
    /// trap meant to fill the drive.
    Huge {
        archive: PathBuf,
        packed: u64,
        unpacked: u64,
    },
}

/// The answer to a [`Question`].
#[derive(Clone, PartialEq)]
pub enum Reply {
    Clash { choice: Choice, all: bool },
    Password(String),
    GoOn,
    Cancel,
}

/// Answers questions without a window, for tests.
pub type Answers = Box<dyn FnMut(&Question) -> Reply + Send>;

/// Shared between an operation and whoever watches it.
pub struct Progress {
    pub total_bytes: AtomicU64,
    pub done_bytes: AtomicU64,
    pub total_items: AtomicU64,
    pub done_items: AtomicU64,
    /// Bytes to compare after all has been copied, and how many are done.
    pub(super) to_check: AtomicU64,
    pub(super) checked: AtomicU64,
    pub cancel: AtomicBool,
    pub pause: AtomicBool,
    /// Leave out the file being worked on and go on with the next one.
    pub skip: AtomicBool,
    /// Milliseconds spent paused or waiting for an answer.
    idle: AtomicU64,
    phase: AtomicU8,
    current: Mutex<PathBuf>,
    question: Mutex<(Option<Question>, Option<Reply>)>,
    answered: Condvar,
    pub answers: Mutex<Option<Answers>>,
    /// Called when a question comes up, so that the window shows it at once.
    pub wake: Mutex<Option<Box<dyn Fn() + Send>>>,
    pub started: Instant,
}

impl Default for Progress {
    fn default() -> Self {
        Self {
            total_bytes: 0.into(),
            done_bytes: 0.into(),
            total_items: 0.into(),
            done_items: 0.into(),
            to_check: 0.into(),
            checked: 0.into(),
            cancel: false.into(),
            pause: false.into(),
            skip: false.into(),
            idle: 0.into(),
            phase: (Phase::Counting as u8).into(),
            current: Mutex::default(),
            question: Mutex::default(),
            answered: Condvar::new(),
            answers: Mutex::default(),
            wake: Mutex::default(),
            started: Instant::now(),
        }
    }
}

impl Progress {
    /// What it is doing now.
    pub fn phase(&self) -> Phase {
        match self.phase.load(Relaxed) {
            0 => Phase::Counting,
            1 => Phase::Working,
            2 => Phase::Flushing,
            3 => Phase::Checking,
            _ => Phase::Done,
        }
    }
    pub(in crate::core) fn set(&self, p: Phase) {
        self.phase.store(p as u8, Relaxed);
    }

    /// Asked before every piece of work, so this is also where a pause waits.
    pub fn cancelled(&self) -> bool {
        const STEP: u64 = 50;
        while self.pause.load(Relaxed) && !self.cancel.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(STEP));
            self.idle.fetch_add(STEP, Relaxed);
        }
        self.cancel.load(Relaxed)
    }

    /// Seconds of real work so far, without pauses and questions.
    pub fn worked(&self) -> f64 {
        (self.started.elapsed().as_secs_f64() - self.idle.load(Relaxed) as f64 / 1000.0).max(0.0)
    }

    pub(in crate::core) fn say(&self, p: &Path) {
        p.clone_into(&mut lock(&self.current));
    }
    /// The item being worked on.
    pub fn current(&self) -> PathBuf {
        lock(&self.current).clone()
    }

    /// How much is done, from 0 to 1. `None` while nobody knows how much there
    /// is. Never quite 1 before the operation has ended.
    pub fn fraction(&self) -> Option<f32> {
        if self.phase() == Phase::Done {
            return Some(1.0);
        }
        if self.phase() == Phase::Counting {
            return None;
        }
        let of = |done: &AtomicU64, total: &AtomicU64| {
            let total = total.load(Relaxed);
            (total > 0).then(|| (done.load(Relaxed) as f64 / total as f64).min(0.99) as f32)
        };
        if self.phase() == Phase::Checking {
            return of(&self.checked, &self.to_check);
        }
        of(&self.done_bytes, &self.total_bytes).or_else(|| of(&self.done_items, &self.total_items))
    }

    /// Ask, and wait until somebody answers or stops the operation.
    pub(in crate::core) fn ask(&self, q: Question) -> Reply {
        if let Some(f) = lock(&self.answers).as_mut() {
            return f(&q);
        }
        let since = Instant::now();
        let mut slot = lock(&self.question);
        *slot = (Some(q), None);
        if let Some(wake) = lock(&self.wake).as_ref() {
            wake();
        }
        let reply = loop {
            if let Some(r) = slot.1.take() {
                break r;
            }
            if self.cancel.load(Relaxed) {
                break Reply::Cancel;
            }
            // Looks at `cancel` now and then, which nobody signals.
            slot = self.answered.wait_timeout(slot, Duration::from_millis(100)).unwrap_or_else(|e| e.into_inner()).0;
        };
        *slot = (None, None);
        drop(slot);
        self.idle.fetch_add(since.elapsed().as_millis() as u64, Relaxed);
        reply
    }

    /// The question that is waiting for an answer.
    pub fn question(&self) -> Option<Question> {
        lock(&self.question).0.clone()
    }

    /// Answer the question that is open.
    pub fn reply(&self, r: Reply) {
        let mut slot = lock(&self.question);
        // Only to a question that is still open: a second click is no answer
        // to whatever is asked next.
        if slot.0.take().is_some() {
            slot.1 = Some(r);
            self.answered.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn never_all_done_before_the_end() {
        let p = Progress::default();
        assert_eq!(p.fraction(), None);
        p.set(Phase::Working);
        assert_eq!(p.fraction(), None, "nothing to divide by");
        p.total_items.store(2, Relaxed);
        p.done_items.store(2, Relaxed);
        assert!(p.fraction().unwrap() < 1.0);
        p.total_bytes.store(u64::MAX, Relaxed);
        p.done_bytes.store(u64::MAX / 2, Relaxed);
        assert!((p.fraction().unwrap() - 0.5).abs() < 0.01);
        p.done_bytes.store(u64::MAX, Relaxed);
        assert!(p.fraction().unwrap() < 1.0);
        p.set(Phase::Done);
        assert_eq!(p.fraction(), Some(1.0));
    }

    #[test]
    fn questions_wait_for_an_answer_or_a_stop() {
        let p = Arc::new(Progress::default());
        let ask = |p: &Arc<Progress>| {
            let q = p.clone();
            std::thread::spawn(move || q.ask(Question::Password { archive: "/a.zip".into(), wrong: false }))
        };
        let until = |p: &Progress| {
            while p.question().is_none() {
                std::thread::yield_now();
            }
        };
        p.reply(Reply::GoOn); // Nobody asked: must not answer the next one.
        let t = ask(&p);
        until(&p);
        p.reply(Reply::Password("x".into()));
        p.reply(Reply::Cancel); // A second click.
        assert!(t.join().unwrap() == Reply::Password("x".into()));
        assert!(p.question().is_none());
        let t = ask(&p);
        until(&p);
        p.cancel.store(true, Relaxed);
        assert!(t.join().unwrap() == Reply::Cancel);
    }
}
