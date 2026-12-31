//! The list of file jobs: what runs, what waits and what has ended.
//!
//! Every job has a thread of its own, but only a few run at the same time, and
//! two that would disturb each other run one after the other.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::identity::Identity;
use super::ops::{self, Failure, Meant, Op, Outcome, Phase, Progress, Touches};
use super::sync::{lock, spawn, spawn_deep};

/// More would only make the drives slower.
pub const AT_ONCE: usize = 3;
/// How many ended jobs stay in the list.
const KEPT: usize = 30;
/// Room for folders nested thousands deep. Only reserved.
const STACK: usize = 128 << 20;

/// What a job is doing.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum State {
    /// Waits for its turn, or for the job with this title.
    Queued(Option<String>),
    Preparing,
    Running,
    Paused,
    /// Has asked something.
    Waiting,
    /// Everything is copied; the drive is still writing.
    Finishing,
    /// Everything is copied, and is compared before the originals go.
    Checking,
    Cancelling,
    Cancelled,
    Completed,
    CompletedWithErrors,
    Failed,
}

impl State {
    /// Is there nothing more to come?
    pub fn ended(&self) -> bool {
        matches!(self, State::Cancelled | State::Completed | State::CompletedWithErrors | State::Failed)
    }
}

/// What is left to say about a job that has ended.
pub struct End {
    pub errors: Vec<Failure>,
    pub state: State,
    pub skipped: u64,
    /// Seconds of work.
    pub took: f64,
    pub again: Option<Op>,
}

/// One file operation, from being asked for until it leaves the list.
pub struct Job {
    pub id: u64,
    pub title: String,
    /// What to say when it has worked.
    pub done: String,
    /// One sentence on what an error means for the files.
    pub after: &'static str,
    /// Where things come from and go to, if that is one place.
    pub from: Option<PathBuf>,
    pub to: Option<PathBuf>,
    pub progress: Arc<Progress>,
    /// When it was asked for, which can be long before it begins.
    pub asked: Instant,
    pub end: Option<End>,
    /// Single files can be left out while it runs.
    pub copies: bool,
    op: Option<Op>,
    /// Which items it is about, if it has to wait. By the time it starts, others
    /// can have come to their places.
    meant: Option<Receiver<Meant>>,
    touches: Touches,
    flush: bool,
    outcome: Arc<Mutex<Option<Outcome>>>,
    speed: Speed,
}

/// Bytes per second over the last few seconds.
#[derive(Default)]
struct Speed(VecDeque<(f64, u64)>);

impl Speed {
    const WINDOW: f64 = 5.0;

    fn sample(&mut self, at: f64, bytes: u64) {
        if self.0.back().is_some_and(|l| at - l.0 < 0.2) {
            return;
        }
        self.0.push_back((at, bytes));
        while self.0.len() > 2 && at - self.0[0].0 > Self::WINDOW {
            self.0.pop_front();
        }
    }

    fn now(&self) -> Option<f64> {
        let (a, b) = (self.0.front()?, self.0.back()?);
        let secs = b.0 - a.0;
        (secs >= 0.5).then(|| b.1.saturating_sub(a.1) as f64 / secs)
    }
}

/// Seconds left. `None` rather than a number that means nothing.
fn left(speed: f64, done: u64, total: u64, worked: f64) -> Option<f64> {
    if total == 0 || done > total || speed < 1.0 || worked < 1.5 {
        return None;
    }
    let secs = (total - done) as f64 / speed;
    (secs < 4.0 * 86_400.0).then_some(secs)
}

impl Job {
    /// It has to wait. So look now at what it is about, in the background, as a
    /// drive can take its time to answer.
    fn look(&mut self) {
        let items = self.op.as_ref().map(Op::takes).unwrap_or_default();
        if items.is_empty() {
            return;
        }
        let (tx, rx) = channel();
        let look = move || {
            let all = items.into_iter().filter_map(|p| Some((Identity::at(&p).ok()?, p)));
            let _ = tx.send(all.map(|(id, p)| (p, id)).collect());
        };
        if spawn("look", look) {
            self.meant = Some(rx);
        }
    }

    /// What it is doing now. Whether it waits is for [`Jobs::state`] to say.
    pub fn state(&self) -> State {
        if let Some(e) = &self.end {
            return e.state.clone();
        }
        let g = &self.progress;
        if self.op.is_some() {
            State::Queued(None)
        } else if g.cancel.load(Relaxed) {
            State::Cancelling
        } else if g.question().is_some() {
            State::Waiting
        } else if g.pause.load(Relaxed) {
            State::Paused
        } else {
            match g.phase() {
                Phase::Counting => State::Preparing,
                Phase::Working => State::Running,
                Phase::Checking => State::Checking,
                Phase::Flushing | Phase::Done => State::Finishing,
            }
        }
    }

    /// Bytes per second and seconds left, as far as they can be told.
    pub fn pace(&mut self) -> (Option<f64>, Option<f64>) {
        let g = &self.progress;
        let (done, total, worked) = (g.done_bytes.load(Relaxed), g.total_bytes.load(Relaxed), g.worked());
        if g.phase() == Phase::Working {
            self.speed.sample(worked, done);
        }
        let s = self.speed.now().filter(|_| total > 0);
        (s, s.and_then(|s| left(s, done, total, worked)))
    }
}

/// Calls back from the thread of a job.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Event {
    Ended(u64),
    /// It has a question.
    Asks,
}

type Tell = Arc<dyn Fn(Event) + Send + Sync>;

/// One file operation, from being asked for until it leaves the list.
pub struct Jobs {
    all: Vec<Job>,
    next: u64,
    tell: Tell,
}

/// Puts the outcome where the window finds it, also if the job panics.
struct Report {
    id: u64,
    outcome: Arc<Mutex<Option<Outcome>>>,
    tell: Tell,
}

impl Drop for Report {
    fn drop(&mut self) {
        let mut o = lock(&self.outcome);
        if o.is_none() {
            let msg = "Something went wrong inside Platter, and this was not finished. Your original files were not removed. The log says more";
            *o = Some(Outcome::failed(std::path::Path::new("Platter"), msg.into()));
        }
        drop(o);
        (self.tell)(Event::Ended(self.id));
    }
}

impl Jobs {
    /// `tell` is called from the threads of the jobs.
    pub fn new(tell: impl Fn(Event) + Send + Sync + 'static) -> Self {
        Self { all: Vec::new(), next: 1, tell: Arc::new(tell) }
    }

    /// Put a job on the list. It starts now, or when others have ended.
    pub fn add(&mut self, op: Op, title: String, done: String, flush: bool) -> u64 {
        let id = self.next;
        self.next += 1;
        let (from, to) = op.places();
        self.all.push(Job {
            id,
            title,
            done,
            after: op.after(),
            from,
            to,
            progress: Arc::default(),
            asked: Instant::now(),
            end: None,
            copies: matches!(op, Op::Copy { .. } | Op::Move { .. } | Op::Transfer { .. }),
            touches: op.touches(),
            op: Some(op),
            meant: None,
            flush,
            outcome: Arc::default(),
            speed: Speed::default(),
        });
        self.start_next();
        if let Some(j) = self.all.last_mut().filter(|j| j.id == id) {
            j.look();
        }
        id
    }

    fn running(j: &Job) -> bool {
        j.op.is_none() && j.end.is_none()
    }

    /// The job this one has to wait for: one before it that would be disturbed.
    fn behind(&self, i: usize) -> Option<&Job> {
        self.all
            .iter()
            .enumerate()
            .filter(|(k, j)| j.end.is_none() && (Self::running(j) || *k < i) && *k != i)
            .map(|j| j.1)
            .find(|j| j.touches.clash(&self.all[i].touches))
    }

    fn start_next(&mut self) {
        for i in 0..self.all.len() {
            if self.all.iter().filter(|j| Self::running(j)).count() >= AT_ONCE {
                return;
            }
            if self.all[i].op.is_none() || self.all[i].end.is_some() || self.behind(i).is_some() {
                continue;
            }
            let j = &mut self.all[i];
            let Some(op) = j.op.take() else { continue };
            // A new one, as the time it waited is no time it worked.
            j.progress = Arc::default();
            let tell = self.tell.clone();
            *lock(&j.progress.wake) = Some(Box::new(move || tell(Event::Asks)));
            let (progress, outcome, tell, id, flush) =
                (j.progress.clone(), j.outcome.clone(), self.tell.clone(), j.id, j.flush);
            let meant = j.meant.take();
            let report = Report { id, outcome, tell };
            // If no thread can be started, dropping the report says so.
            let _ = spawn_deep("file-job", STACK, move || {
                let report = report;
                let meant = meant.and_then(|m| m.recv().ok()).unwrap_or_default();
                let o = ops::run(op.exactly(meant), &progress, flush);
                *lock(&report.outcome) = Some(o);
            });
        }
    }

    /// A job said that it has ended. Gives back what it did, once.
    pub fn finish(&mut self, id: u64) -> Option<(usize, Outcome)> {
        let i = self.all.iter().position(|j| j.id == id && j.end.is_none())?;
        let j = &mut self.all[i];
        let mut o = lock(&j.outcome).take()?;
        let state = if o.cancelled {
            State::Cancelled
        } else if o.errors.is_empty() {
            State::Completed
        } else if o.results.is_empty() && o.undo.is_none() {
            State::Failed
        } else {
            State::CompletedWithErrors
        };
        j.end = Some(End {
            errors: o.errors.clone(),
            state,
            skipped: o.skipped,
            took: j.progress.worked(),
            again: o.again.take().map(|b| *b),
        });
        self.start_next();
        while self.all.iter().filter(|j| j.end.is_some()).count() > KEPT {
            let Some(old) = self.all.iter().position(|j| j.end.is_some()) else { break };
            self.all.remove(old);
        }
        let i = self.all.iter().position(|j| j.id == id)?;
        Some((i, o))
    }

    /// Every job, the oldest first.
    pub fn all(&self) -> &[Job] {
        &self.all
    }
    /// The same, to keep notes about how they are shown.
    pub fn all_mut(&mut self) -> &mut [Job] {
        &mut self.all
    }
    /// The job with this number.
    pub fn get(&self, id: u64) -> Option<&Job> {
        self.all.iter().find(|j| j.id == id)
    }

    /// Like [`Job::state`], and says what a waiting job is waiting for.
    pub fn state(&self, i: usize) -> State {
        match self.all[i].state() {
            State::Queued(_) => State::Queued(self.behind(i).map(|j| j.title.clone())),
            s => s,
        }
    }

    /// How many have not ended.
    pub fn active(&self) -> usize {
        self.all.iter().filter(|j| j.end.is_none()).count()
    }

    /// Stop a job, or take it off the list if its turn has not come yet.
    pub fn cancel(&mut self, id: u64) {
        let Some(j) = self.all.iter_mut().find(|j| j.id == id && j.end.is_none()) else { return };
        if j.op.take().is_some() {
            j.end = Some(End { errors: Vec::new(), state: State::Cancelled, skipped: 0, took: 0.0, again: None });
            self.start_next();
        } else {
            j.progress.cancel.store(true, Relaxed);
        }
    }

    /// The first question that waits for an answer.
    pub fn question(&self) -> Option<(u64, ops::Question)> {
        self.all
            .iter()
            .filter(|j| Self::running(j) && !j.progress.cancel.load(Relaxed))
            .find_map(|j| Some((j.id, j.progress.question()?)))
    }

    /// The operation that does the rest of an ended one, for another try.
    pub fn take_again(&mut self, id: u64) -> Option<(Op, String, String, bool)> {
        let j = self.all.iter_mut().find(|j| j.id == id)?;
        let op = j.end.as_mut()?.again.take()?;
        Some((op, j.title.clone(), j.done.clone(), j.flush))
    }

    /// Clear the list of what is over.
    pub fn forget_ended(&mut self) {
        self.all.retain(|j| j.end.is_none());
    }

    /// The window closes: stop everything and give running jobs a moment to
    /// remove what they have not finished.
    pub fn stop_all(&mut self, wait: std::time::Duration) {
        let ids: Vec<u64> = self.all.iter().filter(|j| j.end.is_none()).map(|j| j.id).collect();
        // From the last one, or stopping one would start the next.
        for id in ids.into_iter().rev() {
            self.cancel(id);
        }
        let until = std::time::Instant::now() + wait;
        while std::time::Instant::now() < until
            && self.all.iter().any(|j| Self::running(j) && lock(&j.outcome).is_none())
        {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::ops::Conflict;
    use std::time::Duration;

    fn list() -> (Jobs, Receiver<Event>) {
        let (tx, rx) = channel();
        let tx = Mutex::new(tx);
        (
            Jobs::new(move |e| {
                let _ = lock(&tx).send(e);
            }),
            rx,
        )
    }
    fn copy(from: &std::path::Path, to: &std::path::Path) -> Op {
        Op::Copy { items: vec![from.into()], to: to.into(), conflict: Conflict::KeepBoth }
    }
    fn add(j: &mut Jobs, op: Op, name: &str) -> u64 {
        j.add(op, name.into(), String::new(), false)
    }
    fn until_all_ended(j: &mut Jobs, rx: &Receiver<Event>) {
        while j.active() > 0 {
            if let Event::Ended(id) = rx.recv_timeout(Duration::from_secs(20)).expect("a job hangs") {
                j.finish(id);
            }
        }
    }

    #[test]
    fn many_jobs_run_a_few_at_a_time_and_all_end() {
        let d = tempfile::tempdir().unwrap();
        let (mut j, rx) = list();
        for k in 0..12 {
            std::fs::write(d.path().join(format!("f{k}")), "x").unwrap();
            std::fs::create_dir(d.path().join(format!("to{k}"))).unwrap();
        }
        for k in 0..12 {
            add(&mut j, copy(&d.path().join(format!("f{k}")), &d.path().join(format!("to{k}"))), "c");
            assert!(j.all.iter().filter(|j| Jobs::running(j)).count() <= AT_ONCE);
        }
        until_all_ended(&mut j, &rx);
        assert!((0..12).all(|k| d.path().join(format!("to{k}/f{k}")).exists()));
        assert!(j.all().iter().all(|j| j.state() == State::Completed));
        j.forget_ended();
        assert!(j.all().is_empty());
    }

    #[test]
    fn a_job_waits_for_the_one_it_would_disturb() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c) = (d.path().join("a"), d.path().join("b"), d.path().join("c"));
        for p in [&a, &b, &c] {
            std::fs::create_dir(p).unwrap();
        }
        std::fs::write(a.join("f"), vec![1u8; 40 << 20]).unwrap();
        let (mut j, rx) = list();
        let first = add(&mut j, copy(&a, &b), "first");
        j.get(first).unwrap().progress.pause.store(true, Relaxed);
        add(&mut j, Op::Delete(vec![a.clone()]), "second");
        assert_eq!(j.state(1), State::Queued(Some("first".into())));
        let third = add(&mut j, copy(&c, &b), "third");
        assert!(!matches!(j.get(third).unwrap().state(), State::Queued(_)), "has nothing to do with the others");
        std::thread::sleep(Duration::from_millis(60));
        assert!(a.join("f").exists());
        j.get(first).unwrap().progress.pause.store(false, Relaxed);
        until_all_ended(&mut j, &rx);
        assert!(!a.exists());
        assert_eq!(std::fs::metadata(b.join("a/f")).unwrap().len(), 40 << 20);
    }

    #[test]
    fn a_waiting_job_can_be_taken_off_the_list() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("f");
        std::fs::write(&f, vec![1u8; 30 << 20]).unwrap();
        std::fs::create_dir(d.path().join("to")).unwrap();
        let (mut j, rx) = list();
        let first = add(&mut j, copy(&f, &d.path().join("to")), "copy");
        j.get(first).unwrap().progress.pause.store(true, Relaxed);
        let second = add(&mut j, Op::Delete(vec![f.clone()]), "delete");
        j.cancel(second);
        j.cancel(second); // A second click.
        assert_eq!(j.get(second).unwrap().state(), State::Cancelled);
        j.cancel(first);
        until_all_ended(&mut j, &rx);
        assert_eq!(j.get(first).unwrap().state(), State::Cancelled);
        assert!(f.exists() && std::fs::read_dir(d.path().join("to")).unwrap().next().is_none());
    }

    #[test]
    fn a_job_that_panics_is_reported_and_the_next_one_runs() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("f");
        for n in ["f", "to/f"] {
            std::fs::create_dir_all(d.path().join(n).parent().unwrap()).unwrap();
            std::fs::write(d.path().join(n), "x").unwrap();
        }
        let (mut j, rx) = list();
        let op = Op::Copy { items: vec![f.clone()], to: d.path().join("to"), conflict: Conflict::Ask };
        let id = add(&mut j, op, "asks");
        // It asks what to do with the name that is taken, and the answer fails.
        *lock(&j.get(id).unwrap().progress.answers) = Some(Box::new(|_| panic!("on purpose")));
        while j.active() > 0 {
            match rx.recv_timeout(Duration::from_secs(10)).expect("no report") {
                Event::Ended(id) => drop(j.finish(id)),
                // It was quicker than this test: answer in the usual way.
                Event::Asks => j.cancel(id),
            }
        }
        assert!(j.get(id).unwrap().state().ended());
        let next = add(&mut j, Op::Link { items: vec![f.clone()], to: d.path().join("to") }, "next");
        until_all_ended(&mut j, &rx);
        assert_eq!(j.get(next).unwrap().state(), State::Completed);
        assert_eq!(std::fs::read(&f).unwrap(), b"x");
    }

    /// As when the window is closed while there is a lot to do.
    #[test]
    fn stopping_everything_leaves_nothing_half_done() {
        let d = tempfile::tempdir().unwrap();
        let (mut j, rx) = list();
        for k in 0..6 {
            std::fs::create_dir(d.path().join(format!("to{k}"))).unwrap();
            std::fs::write(d.path().join(format!("f{k}")), vec![1u8; 8 << 20]).unwrap();
            let id = add(&mut j, copy(&d.path().join(format!("f{k}")), &d.path().join(format!("to{k}"))), "c");
            j.get(id).unwrap().progress.pause.store(k < 2, Relaxed);
        }
        j.stop_all(Duration::from_secs(20));
        until_all_ended(&mut j, &rx);
        for k in 0..6 {
            assert!(d.path().join(format!("f{k}")).exists());
            for e in std::fs::read_dir(d.path().join(format!("to{k}"))).unwrap() {
                let e = e.unwrap();
                assert_eq!(e.file_name().to_string_lossy(), format!("f{k}"), "left behind");
                assert_eq!(e.metadata().unwrap().len(), 8 << 20, "only half of it");
            }
        }
        assert!(j.all().iter().any(|j| j.state() == State::Cancelled));
        assert!(j.question().is_none());
    }

    #[test]
    fn only_the_latest_are_remembered() {
        let d = tempfile::tempdir().unwrap();
        let (mut j, rx) = list();
        for k in 0..KEPT + 5 {
            add(&mut j, Op::Delete(vec![d.path().join(format!("gone{k}"))]), "c");
            until_all_ended(&mut j, &rx);
        }
        assert!(j.all().len() <= KEPT, "{}", j.all().len());
        assert!(j.all().iter().all(|j| j.state().ended()));
        assert!(j.finish(12345).is_none());
        j.cancel(12345);
    }

    #[test]
    fn times_that_mean_nothing_are_not_shown() {
        assert_eq!(left(100.0, 0, 0, 10.0), None);
        assert_eq!(left(0.0, 5, 10, 10.0), None);
        assert_eq!(left(1.0, 0, u64::MAX, 10.0), None);
        assert_eq!(left(10.0, 20, 10, 10.0), None);
        assert_eq!(left(10.0, 0, 100, 0.1), None);
        assert_eq!(left(10.0, 0, 100, 10.0), Some(10.0));
        let mut s = Speed::default();
        assert_eq!(s.now(), None);
        for k in 0..100 {
            s.sample(k as f64, k * 50);
        }
        assert_eq!(s.now(), Some(50.0));
        assert!(s.0.len() < 10);
    }
}
