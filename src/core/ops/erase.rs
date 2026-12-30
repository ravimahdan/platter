//! Deleting for good.

use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::fs::Metadata;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, Stat, fstat, openat, statat, unlinkat};
use rustix::time::{ClockId, clock_gettime};

use super::{Failure, Progress, explain};
use crate::core::aside::Asides;
use crate::core::fmt;
use crate::core::identity::{Identity, Seen, changed, exact};

/// Far deeper than anything made on purpose, and well within the stack that
/// threads for file jobs have.
const DEEPEST: u32 = 20_000;

const LATER: &str = "It was put there or changed while the folder was being deleted, so it was kept";

/// Deletes one item after the other.
///
/// Each of them first steps aside under a hidden name, and is looked at once more
/// there. So what somebody puts in its place at the very last moment stays. If
/// not all of it can be deleted, what is left gets its name back.
///
/// Every folder is opened by its name inside the one above it, and never
/// through a link. So nobody can swap a folder for a link while this is
/// running and have it delete something else.
///
/// Another program may be at work inside a folder and have it open, and then no
/// hidden name keeps it out. So what has been put there or changed since the
/// deleting began is not deleted with the rest.
pub(super) struct Eraser<'a> {
    pub progress: &'a Progress,
    pub errors: Vec<Failure>,
    pub asides: Asides,
    before: Before,
    /// Can the dates be relied on where the item is that goes now?
    exact: bool,
}

/// How it was when the deleting began.
struct Before {
    /// Whatever has been done to a file since then has a date from here on.
    since: Time,
    /// The folders that were there. Their dates do not tell whether one came from
    /// elsewhere or has only got something new in it.
    folders: HashSet<Identity>,
    /// Files with several names that have lost one here, and the date from that.
    ours: HashMap<(u64, u64), Time>,
}

/// Seconds and billionths.
type Time = (i64, i64);

fn touched(s: &Stat) -> Time {
    (s.st_ctime, s.st_ctime_nsec as i64)
}

/// Files get their dates from the one that goes in steps, of some thousandths of
/// a second, or from the exact one if somebody has just looked at them.
fn clock(id: ClockId) -> Time {
    let t = clock_gettime(id);
    (t.tv_sec, t.tv_nsec)
}

impl Before {
    /// Looks at all of it, and counts it for the progress.
    fn of<'a>(items: impl Iterator<Item = &'a Path>, progress: &Progress) -> Self {
        let mut b = Self { since: clock(ClockId::RealtimeCoarse), folders: HashSet::new(), ours: HashMap::new() };
        let all: Vec<_> = items.filter_map(|p| Some((p, std::fs::symlink_metadata(p).ok()?))).collect();
        if all.iter().any(|(_, m)| m.is_dir()) {
            // A date can be exact, or that of the last step. So once a step has come
            // after this moment, all that is done has a later date than what was done
            // before. Not for ever, as somebody could set the clock back meanwhile.
            let now = clock(ClockId::Realtime);
            for _ in 0..100 {
                b.since = clock(ClockId::RealtimeCoarse);
                if b.since > now {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        all.iter().for_each(|(p, m)| b.look(p, m, progress));
        b
    }

    fn look(&mut self, p: &Path, m: &Metadata, progress: &Progress) {
        if progress.cancelled() {
            return;
        }
        progress.total_items.fetch_add(1, Relaxed);
        if m.is_dir() {
            self.folders.insert(Identity::of(m));
            for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
                if let Ok(m) = e.metadata() {
                    self.look(&e.path(), &m, progress);
                }
            }
        }
    }

    /// Has somebody else done something to this file since? A date that is still
    /// to come is from a clock that was wrong once, and says nothing.
    fn changed(&self, s: &Stat) -> bool {
        let t = touched(s);
        t >= self.since && t <= clock(ClockId::Realtime) && self.ours.get(&(s.st_dev, s.st_ino)) != Some(&t)
    }
}

impl<'a> Eraser<'a> {
    /// For these, which are all looked at before the first one goes.
    pub fn new<'p>(items: impl Iterator<Item = &'p Path>, progress: &'a Progress) -> Self {
        let before = Before::of(items, progress);
        Self { progress, errors: Vec::new(), asides: Asides::default(), before, exact: false }
    }

    /// `true` if it is gone completely.
    pub fn erase(&mut self, s: &Seen) -> bool {
        let p = &*s.path;
        if self.progress.cancelled() {
            return false;
        }
        self.exact = exact(p);
        let a = match self.asides.take(p, s.id(), s.place()) {
            Ok(a) => a,
            Err(e) => return self.fail(p, e),
        };
        let gone = match CString::new(a.hidden().as_bytes()) {
            Ok(name) => self.one(a.dir(), &name, p, s.id().dev, 0),
            Err(_) => false,
        };
        if !gone {
            match self.asides.back(a) {
                Ok(at) if at.file_name() == p.file_name() => {}
                Ok(at) => {
                    let msg = format!("What is left of it is called “{}” now, as its name was taken", fmt::name(&at));
                    self.errors.push((p.into(), msg));
                }
                Err(e) => self.errors.push((p.into(), e.to_string())),
            }
        }
        gone
    }

    fn fail(&mut self, p: &Path, e: io::Error) -> bool {
        self.errors.push((p.into(), explain(&e)));
        false
    }

    fn one(&mut self, dir: std::os::fd::BorrowedFd<'_>, name: &std::ffi::CStr, p: &Path, dev: u64, depth: u32) -> bool {
        if self.progress.cancelled() {
            return false;
        }
        let st = match statat(dir, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(s) => s,
            Err(e) => return self.fail(p, e.into()),
        };
        let folder = FileType::from_raw_mode(st.st_mode) == FileType::Directory;
        // The item itself is the one that was meant, however it looks by now.
        if depth > 0 && self.exact {
            let later = if folder {
                Identity::inside(dir, std::ffi::OsStr::from_bytes(name.to_bytes()))
                    .is_ok_and(|id| !self.before.folders.contains(&id))
            } else {
                self.before.changed(&st)
            };
            if later {
                self.errors.push((p.into(), LATER.into()));
                return false;
            }
        }
        let mut flags = AtFlags::empty();
        // Its other names get a new date when this one goes.
        let mut others = None;
        if folder {
            if st.st_dev != dev {
                self.errors.push((p.into(), "Another drive is mounted here, so it was left alone".into()));
                return false;
            }
            if depth > DEEPEST {
                self.errors.push((p.into(), "The folders are nested too deeply".into()));
                return false;
            }
            if !self.contents(dir, name, p, (dev, st.st_ino), depth) {
                return false;
            }
            flags = AtFlags::REMOVEDIR;
        } else if st.st_nlink > 1 {
            let how = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            others = openat(dir, name, how, Mode::empty()).ok();
        }
        if let Err(e) = unlinkat(dir, name, flags) {
            return self.fail(p, e.into());
        }
        if let Some(now) = others.and_then(|f| fstat(f).ok())
            && (now.st_dev, now.st_ino) == (st.st_dev, st.st_ino)
            && (now.st_size, now.st_mtime, now.st_mtime_nsec) == (st.st_size, st.st_mtime, st.st_mtime_nsec)
        {
            self.before.ours.insert((st.st_dev, st.st_ino), touched(&now));
        }
        self.progress.done_items.fetch_add(1, Relaxed);
        true
    }

    fn contents(
        &mut self,
        dir: std::os::fd::BorrowedFd<'_>,
        name: &std::ffi::CStr,
        p: &Path,
        id: (u64, u64),
        depth: u32,
    ) -> bool {
        let open = || -> io::Result<(OwnedFd, Vec<CString>)> {
            let fd = openat(
                dir,
                name,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )?;
            let st = fstat(&fd)?;
            if (st.st_dev, st.st_ino) != id {
                return Err(changed());
            }
            // All names first: a folder must not change while it is read.
            let mut names = Vec::new();
            for e in Dir::read_from(&fd)? {
                let e = e?;
                if !matches!(e.file_name().to_bytes(), b"." | b"..") {
                    names.push(e.file_name().to_owned());
                }
            }
            Ok((fd, names))
        };
        let (fd, names) = match open() {
            Ok(x) => x,
            Err(e) => return self.fail(p, e),
        };
        self.progress.say(p);
        let mut all = true;
        for n in names {
            let child = p.join(std::ffi::OsStr::from_bytes(n.to_bytes()));
            all &= self.one(fd.as_fd(), &n, &child, id.0, depth + 1);
            if self.progress.cancelled() {
                return false;
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_dates_since_the_beginning_count() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        std::fs::write(&p, "1").unwrap();
        let look = || rustix::fs::stat(&p).unwrap();
        // Made right before, and still not taken for something new.
        let mut b = Before::of(std::iter::once(d.path()), &Progress::default());
        assert!(!b.changed(&look()));
        assert_eq!(b.folders.len(), 1);
        std::fs::write(&p, "2").unwrap();
        assert!(b.changed(&look()));
        // A clock that was a day ahead once.
        let mut s = look();
        s.st_ctime += 86_400;
        assert!(!b.changed(&s));
        // What was done to it here, and then by somebody else.
        b.ours.insert((s.st_dev, s.st_ino), touched(&look()));
        assert!(!b.changed(&look()));
        std::thread::sleep(Duration::from_millis(20));
        std::fs::hard_link(&p, d.path().join("g")).unwrap();
        assert!(b.changed(&look()));
    }

    #[test]
    fn the_newest_file_from_before_is_still_an_old_one() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        let look = || rustix::fs::stat(&p).unwrap();
        for n in 0..150 {
            // Looked at in between, it gets an exact date for the next change.
            std::fs::write(&p, "1").unwrap();
            look();
            std::fs::write(&p, "2").unwrap();
            let b = Before::of(std::iter::once(d.path()), &Progress::default());
            assert!(!b.changed(&look()), "round {n}: {:?}, {:?}", b.since, touched(&look()));
            std::fs::write(&p, "3").unwrap();
            assert!(b.changed(&look()), "round {n}: {:?}, {:?}", b.since, touched(&look()));
        }
    }
}
