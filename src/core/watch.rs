//! Tells the view when a folder it is showing has changed.
//!
//! The system reports changes through inotify. It cannot always do so: every
//! user has a limited number of its instances and watches, which other programs
//! may have used up, and it never hears of what others do on a network share.
//! Such folders are looked at every few seconds instead, and what is in them too.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rustix::event::{EventfdFlags, PollFd, PollFlags, eventfd, poll};
use rustix::fs::inotify::{self, CreateFlags, WatchFlags};

use super::sync::{lock, spawn};

/// How often folders are looked at that inotify does not report on.
const EVERY: Duration = Duration::from_secs(2);

/// How often to ask for an instance of inotify again if there was none left.
const AGAIN: Duration = Duration::from_secs(10);

/// Folders with more in them are only looked at from outside.
const MANY: usize = if cfg!(test) { 5_000 } else { 200_000 };

/// So are those where looking at every item takes longer than this, as the other
/// folders wait meanwhile.
const LONGEST: Duration = Duration::from_secs(5);

/// Looking at every item in a folder may take up this part of the time at most,
/// so that a slow server is not kept busy with it.
const SHARE: u32 = 20;

/// The same folder can be on the screen under two paths, through a link. For
/// inotify that is one watch.
type Watches = Mutex<HashMap<i32, Vec<PathBuf>>>;
type Changed = Arc<dyn Fn(PathBuf) + Send + Sync>;

/// When a folder was last changed. `None` if it is not there.
type Stamp = Option<[i64; 4]>;

/// What was seen when a folder was looked at.
#[derive(Clone, Copy)]
struct Seen {
    outside: Stamp,
    /// The names, sizes and dates in it. `None` if there are too many.
    inside: Option<u64>,
    /// `inside` is not known yet. That takes as long as listing the folder,
    /// which nobody should have to wait for.
    fresh: bool,
    /// When all of these may be looked at once more.
    next: Instant,
}

impl Seen {
    fn outside(dir: &Path) -> Self {
        Self { outside: stamp(dir), inside: None, fresh: true, next: Instant::now() }
    }

    fn now(dir: &Path) -> Self {
        let begun = Instant::now();
        // From outside first: what comes in between is then noticed next time.
        let (outside, inside) = (stamp(dir), inside(dir));
        Self { outside, inside, fresh: false, next: Instant::now() + begun.elapsed() * SHARE }
    }

    /// Look again. `None` if nothing has changed.
    fn again(&self, dir: &Path) -> Option<Self> {
        if !self.fresh && stamp(dir) == self.outside && (self.inside.is_none() || Instant::now() < self.next) {
            return None;
        }
        Some(Self::now(dir))
    }

    fn same(&self, other: &Self) -> bool {
        self.outside == other.outside && (other.fresh || self.inside == other.inside)
    }
}

#[derive(Default)]
struct Looks {
    folders: HashMap<PathBuf, Seen>,
    /// The thread for them has been started.
    begun: bool,
    /// There is a new one, to be looked at now.
    fresh: bool,
    over: bool,
}

enum Notices {
    From(Arc<(OwnedFd, OwnedFd)>),
    /// Other programs had used them all up. When to ask once more.
    Later(Instant),
    /// Not wanted.
    #[cfg(test)]
    Never,
}

/// The folders on the screen.
pub struct Watcher {
    /// Reports changes, and ends its thread.
    fds: Mutex<Notices>,
    watches: Arc<Watches>,
    looks: Arc<(Mutex<Looks>, Condvar)>,
    changed: Changed,
}

impl Watcher {
    /// `changed` is called from a thread, at most a few times a second.
    pub fn start(changed: impl Fn(PathBuf) + Send + Sync + 'static) -> Self {
        let w = Self::with(Notices::Later(Instant::now()), changed);
        if w.notices().is_none() {
            log::warn!("no notice of changes, folders are looked at instead");
        }
        w
    }

    fn with(fds: Notices, changed: impl Fn(PathBuf) + Send + Sync + 'static) -> Self {
        Self { fds: Mutex::new(fds), watches: Arc::default(), looks: Arc::default(), changed: Arc::new(changed) }
    }

    /// Where changes are reported. If there was nothing left for that at first,
    /// it is tried again later, as other programs end too.
    fn notices(&self) -> Option<Arc<(OwnedFd, OwnedFd)>> {
        let mut g = lock(&self.fds);
        match &*g {
            Notices::From(fds) => return Some(fds.clone()),
            Notices::Later(at) if *at <= Instant::now() => {}
            _ => return None,
        }
        let fds = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)
            .and_then(|i| Ok(Arc::new((i, eventfd(0, EventfdFlags::CLOEXEC)?))))
            .inspect_err(|e| log::debug!("no notice of changes yet: {e}"))
            .ok()
            .filter(|fds| {
                let (fds, w, c) = (fds.clone(), self.watches.clone(), self.changed.clone());
                spawn("folder-events", move || listen(&fds, &w, &c))
            });
        *g = fds.clone().map_or_else(|| Notices::Later(Instant::now() + AGAIN), Notices::From);
        fds
    }

    /// Watch a folder. Harmless to repeat. Can take long on a drive that does
    /// not answer, so this is not for the thread of the window.
    pub fn add(&self, dir: &Path) {
        if !self.listen_to(dir) || is_remote(dir) {
            self.look_at(dir);
        } else {
            // It may be from before there were notices.
            lock(&self.looks.0).folders.remove(dir);
        }
    }

    fn listen_to(&self, dir: &Path) -> bool {
        let Some(fds) = self.notices() else { return false };
        let what = WatchFlags::CREATE
            | WatchFlags::DELETE
            | WatchFlags::MOVED_FROM
            | WatchFlags::MOVED_TO
            | WatchFlags::CLOSE_WRITE
            | WatchFlags::ATTRIB
            | WatchFlags::DELETE_SELF
            | WatchFlags::MOVE_SELF
            | WatchFlags::ONLYDIR;
        // Not while holding the lock: `retain` would wait for the drive, too.
        let Ok(wd) = inotify::add_watch(&fds.0, dir, what) else { return false };
        let mut watches = lock(&self.watches);
        let paths = watches.entry(wd).or_default();
        if !paths.iter().any(|p| p == dir) {
            paths.push(dir.to_path_buf());
        }
        true
    }

    fn look_at(&self, dir: &Path) {
        let now = Seen::outside(dir);
        let mut g = lock(&self.looks.0);
        g.folders.entry(dir.to_path_buf()).or_insert(now);
        g.fresh = true;
        if !g.begun {
            let (looks, changed) = (self.looks.clone(), self.changed.clone());
            g.begun = spawn("folder-looks", move || look(&looks, &changed));
        }
        self.looks.1.notify_all();
    }

    /// Stop watching everything that is not in `keep`.
    pub fn retain(&self, keep: &HashSet<PathBuf>) {
        lock(&self.looks.0).folders.retain(|p, _| keep.contains(p));
        let Notices::From(fds) = &*lock(&self.fds) else { return };
        lock(&self.watches).retain(|wd, paths| {
            paths.retain(|p| keep.contains(p));
            if paths.is_empty() {
                let _ = inotify::remove_watch(&fds.0, *wd);
            }
            !paths.is_empty()
        });
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        if let Notices::From(fds) = &*lock(&self.fds) {
            let _ = rustix::io::write(&fds.1, &1u64.to_ne_bytes());
        }
        lock(&self.looks.0).over = true;
        self.looks.1.notify_all();
    }
}

fn listen(fds: &(OwnedFd, OwnedFd), watches: &Watches, changed: &Changed) {
    let mut buf = [MaybeUninit::uninit(); 16 * 1024];
    loop {
        let mut both = [PollFd::new(&fds.0, PollFlags::IN), PollFd::new(&fds.1, PollFlags::IN)];
        if let Err(e) = poll(&mut both, None) {
            // Broken off by a signal; anything else would only happen again.
            if e != rustix::io::Errno::INTR {
                std::thread::sleep(Duration::from_secs(1));
            }
            continue;
        }
        if !both[1].revents().is_empty() {
            return;
        }
        // Unpacking an archive sends thousands of events: gather them up.
        std::thread::sleep(Duration::from_millis(50));
        let mut dirty: HashSet<PathBuf> = HashSet::new();
        let mut reader = inotify::Reader::new(&fds.0, &mut buf);
        while let Ok(e) = reader.next() {
            let map = lock(watches);
            if e.wd() < 0 {
                dirty.extend(map.values().flatten().cloned()); // Events were lost.
            } else if let Some(paths) = map.get(&e.wd()) {
                dirty.extend(paths.iter().cloned());
            }
        }
        for p in dirty {
            changed(p);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn look(looks: &(Mutex<Looks>, Condvar), changed: &Changed) {
    loop {
        let folders: Vec<(PathBuf, Seen)> = {
            let g = looks.1.wait_while(lock(&looks.0), |l| l.folders.is_empty() && !l.over);
            let mut g = g.unwrap_or_else(PoisonError::into_inner);
            g.fresh = false;
            g.folders.iter().map(|(p, s)| (p.clone(), *s)).collect()
        };
        for (p, was) in folders {
            let Some(now) = was.again(&p) else { continue };
            // Unless nobody looks at it any more.
            if let Some(s) = lock(&looks.0).folders.get_mut(&p) {
                *s = now;
            } else {
                continue;
            }
            if !now.same(&was) {
                changed(p);
            }
        }
        let g = looks.1.wait_timeout_while(lock(&looks.0), EVERY, |l| !l.over && !l.fresh);
        if g.unwrap_or_else(PoisonError::into_inner).0.over {
            return;
        }
    }
}

fn stamp(dir: &Path) -> Stamp {
    std::fs::metadata(dir).ok().map(|m| [m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec()])
}

/// All that a list of this folder shows, as one number. The order in which the
/// drive names the items does not matter.
fn inside(dir: &Path) -> Option<u64> {
    let begun = Instant::now();
    let mut all = 0u64;
    for (k, e) in std::fs::read_dir(dir).ok()?.enumerate() {
        let (Ok(e), true) = (e, k < MANY && begun.elapsed() < LONGEST) else { return None };
        // One that is gone by now changes the folder as well.
        let Ok(m) = e.metadata() else { continue };
        let mut h = DefaultHasher::new();
        (e.file_name(), m.len(), m.mtime(), m.mtime_nsec(), m.mode()).hash(&mut h);
        all = all.wrapping_add(h.finish());
    }
    Some(all)
}

/// Can others change something in there without this computer hearing of it?
fn is_remote(dir: &Path) -> bool {
    /// NFS, three for Windows shares, FUSE (SFTP, cloud drives), 9P, Ceph, AFS.
    const REMOTE: [u32; 9] =
        [0x6969, 0x517B, 0xFF53_4D42, 0xFE53_4D42, 0x6573_5546, 0x0102_1997, 0x00C3_6400, 0x5346_414F, 0x6B41_4653];
    // The number has another type on other processors; its 32 bits are the same.
    rustix::fs::statfs(dir).is_ok_and(|s| REMOTE.iter().any(|r| i128::from(s.f_type) & 0xFFFF_FFFF == i128::from(*r)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    const LONG: Duration = Duration::from_secs(20);

    fn watcher(deaf: bool) -> (Watcher, Receiver<PathBuf>) {
        let (tx, rx) = channel();
        let changed = move |p| drop(tx.send(p));
        (if deaf { Watcher::with(Notices::Never, changed) } else { Watcher::start(changed) }, rx)
    }

    /// Also when all the instances of inotify are used up.
    #[test]
    fn reports_changes() {
        for deaf in [false, true] {
            let d = tempfile::tempdir().unwrap();
            let sub = d.path().join("sub");
            std::fs::create_dir(&sub).unwrap();
            let (w, rx) = watcher(deaf);
            w.add(&sub);
            w.add(&sub);
            assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
            std::fs::write(sub.join("new"), b"x").unwrap();
            assert_eq!(rx.recv_timeout(LONG).unwrap(), sub);
            std::fs::remove_file(sub.join("new")).unwrap();
            assert_eq!(rx.recv_timeout(LONG).unwrap(), sub);
            std::fs::remove_dir(&sub).unwrap();
            assert_eq!(rx.recv_timeout(LONG).unwrap(), sub);
            w.retain(&HashSet::new());
            assert!(lock(&w.looks.0).folders.is_empty() && lock(&w.watches).is_empty());
        }
    }

    /// Other programs may end, and leave some for us.
    #[test]
    fn notices_are_asked_for_again() {
        let d = tempfile::tempdir().unwrap();
        let (tx, rx) = channel();
        let w = Watcher::with(Notices::Later(Instant::now() + LONG), move |p| drop(tx.send(p)));
        w.add(d.path());
        assert!(lock(&w.watches).is_empty() && lock(&w.looks.0).folders.contains_key(d.path()));
        // There may really be none left for a moment.
        let end = Instant::now() + LONG;
        while lock(&w.watches).is_empty() {
            assert!(Instant::now() < end, "this computer has no instance of inotify left");
            *lock(&w.fds) = Notices::Later(Instant::now());
            w.add(d.path());
            std::thread::sleep(Duration::from_millis(20));
        }
        // From now on nobody has to look any more.
        assert!(lock(&w.looks.0).folders.is_empty());
        std::fs::write(d.path().join("new"), b"x").unwrap();
        assert_eq!(rx.recv_timeout(LONG).unwrap(), d.path());
    }

    /// A file on a server that grows does not change its folder.
    #[test]
    fn a_new_size_is_noticed_without_notices() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("log"), b"x").unwrap();
        let (w, rx) = watcher(true);
        w.add(d.path());
        assert!(rx.recv_timeout(EVERY + Duration::from_secs(1)).is_err(), "nothing has changed");
        std::fs::write(d.path().join("log"), b"longer").unwrap();
        assert_eq!(rx.recv_timeout(LONG).unwrap(), d.path());
        assert!(rx.recv_timeout(EVERY + Duration::from_secs(1)).is_err(), "said twice");
    }

    #[test]
    fn a_very_full_folder_is_only_looked_at_from_outside() {
        let d = tempfile::tempdir().unwrap();
        for k in 0..MANY {
            std::fs::write(d.path().join(k.to_string()), b"").unwrap();
        }
        let was = Seen::now(d.path());
        assert!(was.inside.is_some() && was.again(d.path()).is_none_or(|n| n.same(&was)));
        std::fs::write(d.path().join("one more"), b"").unwrap();
        let now = was.again(d.path()).unwrap();
        assert!(now.inside.is_none() && !now.same(&was));
        assert!(now.again(d.path()).is_none());
    }

    #[test]
    fn a_folder_under_two_paths() {
        let d = tempfile::tempdir().unwrap();
        let (real, link) = (d.path().join("real"), d.path().join("link"));
        std::fs::create_dir(&real).unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let (w, rx) = watcher(false);
        w.add(&real);
        w.add(&link);
        std::fs::write(real.join("a"), b"x").unwrap();
        let mut told = HashSet::new();
        while told.len() < 2 {
            told.insert(rx.recv_timeout(LONG).unwrap());
        }
        // One of them is closed; the other goes on.
        w.retain(&HashSet::from([real.clone()]));
        while rx.recv_timeout(Duration::from_millis(200)).is_ok() {}
        std::fs::write(real.join("b"), b"x").unwrap();
        assert_eq!(rx.recv_timeout(LONG).unwrap(), real);
    }

    /// Its threads end with it, so that nothing goes on holding what it used.
    #[test]
    fn ends() {
        for deaf in [false, true] {
            let d = tempfile::tempdir().unwrap();
            let (w, rx) = watcher(deaf);
            w.add(d.path());
            drop(w);
            // The threads hold the other end of this.
            assert_eq!(rx.recv_timeout(LONG), Err(std::sync::mpsc::RecvTimeoutError::Disconnected));
        }
    }

    #[test]
    fn local_folders_are_not_remote() {
        assert!(!is_remote(Path::new("/proc")) && !is_remote(Path::new("/not there")));
    }
}
