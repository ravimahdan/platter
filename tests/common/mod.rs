//! What the tests of file operations share. Everything happens in temporary
//! folders: the home folder, the Trash and the notes about unfinished work are
//! redirected before anything runs.
#![allow(dead_code)]

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use platter::core::ops::{self, Conflict, Op, Outcome, Phase, Progress, Question, Reply};
use platter::core::trash;

/// The home folder of these tests.
pub fn home() -> PathBuf {
    static HOME: OnceLock<tempfile::TempDir> = OnceLock::new();
    let t = HOME.get_or_init(|| {
        let t = tempfile::tempdir().unwrap();
        let home = t.path().join("home/me");
        fs::create_dir_all(&home).unwrap();
        // SAFETY: runs once, before any test reads the environment: every test
        // begins with `setup`.
        unsafe {
            std::env::set_var("HOME", &home);
            std::env::set_var("XDG_DATA_HOME", t.path().join("data"));
            std::env::set_var("XDG_STATE_HOME", t.path().join("state"));
            std::env::set_var("XDG_CONFIG_HOME", t.path().join("config"));
        }
        t
    });
    // As the app does when it starts.
    platter::core::proc::allow_many_files();
    t.path().join("home/me")
}

pub fn setup() -> tempfile::TempDir {
    let safe = home();
    assert!(trash::home_trash().starts_with(safe.parent().unwrap().parent().unwrap()), "the Trash is the real one");
    tempfile::tempdir().unwrap()
}

/// A temporary folder that may be on a drive shared with others. What a test
/// deletes there goes to the Trash of that drive, where it takes up room until
/// somebody empties it. So it is taken out at the end, and nothing else is.
pub struct Far(tempfile::TempDir);

impl Far {
    pub fn path(&self) -> &Path {
        self.0.path()
    }
}

impl From<tempfile::TempDir> for Far {
    fn from(d: tempfile::TempDir) -> Self {
        Self(d)
    }
}

impl Drop for Far {
    fn drop(&mut self) {
        let (Some(top), Some(own)) = (self.path().parent(), self.path().file_name().and_then(|n| n.to_str())) else {
            return;
        };
        let me = rustix::process::getuid().as_raw();
        for bin in [top.join(format!(".Trash-{me}")), top.join(format!(".Trash/{me}"))] {
            for note in fs::read_dir(bin.join("info")).into_iter().flatten().flatten() {
                let (note, name) = (note.path(), note.file_name());
                // The random name of this folder is in the path of all that was in it.
                let from = fs::read_to_string(&note).unwrap_or_default();
                let from = from.lines().find_map(|l| l.strip_prefix("Path=")).unwrap_or_default();
                let Some(name) = name.to_str().and_then(|n| n.strip_suffix(".trashinfo")) else { continue };
                if from.split('/').next() != Some(own) {
                    continue;
                }
                let item = bin.join("files").join(name);
                match fs::symlink_metadata(&item) {
                    Ok(m) if m.is_dir() => drop(fs::remove_dir_all(&item)),
                    _ => drop(fs::remove_file(&item)),
                }
                let _ = fs::remove_file(note);
            }
        }
    }
}

/// A folder on a different file system from the usual temporary one.
pub fn elsewhere(than: &Path) -> Option<Far> {
    let d = tempfile::tempdir_in("/dev/shm").ok()?;
    let (a, b) = (fs::metadata(than).ok()?.dev(), fs::metadata(d.path()).ok()?.dev());
    if a == b {
        eprintln!("skipped: /dev/shm is not a separate file system here");
        return None;
    }
    Some(Far(d))
}

pub fn put(p: &Path, text: &str) -> PathBuf {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, text).unwrap();
    p.to_path_buf()
}
pub fn text(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p).unwrap()
}
pub fn names(d: &Path) -> Vec<String> {
    let mut v: Vec<_> =
        fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}

/// A thread like the ones the app uses, with room for deep folders.
pub fn deep<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(128 << 20).spawn(f).unwrap().join().unwrap()
}

pub fn go(op: Op) -> Outcome {
    ops::run(op, &Progress::default(), false)
}
/// Carry it out, and answer its questions.
pub fn asked(op: Op, f: impl FnMut(&Question) -> Reply + Send + 'static) -> Outcome {
    let p = Progress::default();
    *p.answers.lock().unwrap() = Some(Box::new(f));
    ops::run(op, &p, false)
}
pub fn no_questions(q: &Question) -> Reply {
    panic!("was not expected to ask: {q:?}")
}
pub fn copy(items: &[&Path], to: &Path, conflict: Conflict) -> Outcome {
    go(Op::Copy { items: items.iter().map(|p| p.to_path_buf()).collect(), to: to.into(), conflict })
}
pub fn mv(items: &[&Path], to: &Path, conflict: Conflict) -> Outcome {
    go(Op::Move { items: items.iter().map(|p| p.to_path_buf()).collect(), to: to.into(), conflict })
}
pub fn undo(o: Outcome) -> Outcome {
    go(Op::Undo(o.undo.expect("can be undone")))
}

/// Wait until a job has got somewhere. False if it has ended before, or if it
/// takes far too long, and then it is stopped: a test must not wait for what
/// can no longer come.
pub fn reached(p: &Progress, there: impl Fn(&Progress) -> bool) -> bool {
    let start = Instant::now();
    loop {
        // In this order: it may get there and end in one go.
        let over = p.phase() == Phase::Done;
        if there(p) {
            return true;
        }
        if over {
            return false;
        }
        if start.elapsed() > Duration::from_secs(60) {
            p.cancel.store(true, Relaxed);
            return false;
        }
        std::thread::yield_now();
    }
}

/// Do something in the middle of a job. If the job never gets there, for example
/// because there is no room for it, nothing was tested. That is a failure, with
/// what the job said.
pub fn in_the_middle(
    op: Op,
    p: &Progress,
    there: impl Fn(&Progress) -> bool + Send,
    change: impl FnOnce() + Send,
) -> Outcome {
    let (o, came) = std::thread::scope(|s| {
        let t = s.spawn(|| {
            let came = reached(p, there);
            if came {
                change();
            }
            came
        });
        (ops::run(op, p, false), t.join())
    });
    match came {
        Ok(true) => o,
        Ok(false) => panic!("the job never got to its middle, so nothing was tested: {:?}", o.errors),
        Err(e) => std::panic::resume_unwind(e),
    }
}

/// Stop a job that is under way, and wait until it stands still. False if it was
/// too late for that, as nothing was left to be copied: on a busy computer it
/// may be far ahead of the test.
pub fn halt(p: &Progress) -> bool {
    // The time it has rested so far is counted while it does.
    let rested = || p.started.elapsed().as_secs_f64() - p.worked();
    let before = rested();
    p.pause.store(true, Relaxed);
    let still = reached(p, |_| rested() > before + 0.04);
    assert!(still || p.phase() == Phase::Done, "the job neither stops nor ends");
    still && p.done_bytes.load(Relaxed) < p.total_bytes.load(Relaxed)
}

/// The same, while the job stands still. It goes on afterwards in any case.
/// `None` if it could not be stopped in time. Then nothing was changed and
/// nothing tested, see `in_time`.
pub fn while_paused(
    op: Op,
    p: &Progress,
    there: impl Fn(&Progress) -> bool + Send,
    change: impl FnOnce() + Send,
) -> Option<Outcome> {
    struct GoOn<'a>(&'a Progress);
    impl Drop for GoOn<'_> {
        fn drop(&mut self) {
            self.0.pause.store(false, Relaxed);
        }
    }
    let mut halted = false;
    let o = in_the_middle(op, p, there, || {
        let _go_on = GoOn(p);
        halted = halt(p);
        if halted {
            change();
        }
    });
    halted.then_some(o)
}

/// Repeat a test, each time with new files, until its job was stopped in time.
pub fn in_time<T>(mut test: impl FnMut() -> Option<T>) -> T {
    (0..50).find_map(|_| test()).expect("the job was stopped too late every time, so nothing was tested")
}

/// So many bytes have been written.
pub fn bytes(n: u64) -> impl Fn(&Progress) -> bool + Send {
    move |p| p.done_bytes.load(Relaxed) >= n
}
/// So many files and folders are done.
pub fn items(n: u64) -> impl Fn(&Progress) -> bool + Send {
    move |p| p.done_items.load(Relaxed) >= n
}

/// Nothing half-done is left in a folder or below it.
pub fn no_leftovers(d: &Path) {
    for e in fs::read_dir(d).unwrap().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        assert!(!n.starts_with(".platter-"), "left behind: {:?}", e.path());
        if e.file_type().unwrap().is_dir() && fs::read_dir(e.path()).is_ok() {
            no_leftovers(&e.path());
        }
    }
}
