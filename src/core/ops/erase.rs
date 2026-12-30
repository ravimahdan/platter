//! Deleting for good.

use std::ffi::CString;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;

use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, fstat, openat, statat, unlinkat};

use super::{Failure, Progress, explain};
use crate::core::aside::Asides;
use crate::core::fmt;
use crate::core::identity::{Seen, changed};

/// Far deeper than anything made on purpose, and well within the stack that
/// threads for file jobs have.
const DEEPEST: u32 = 20_000;

/// Deletes one item after the other.
///
/// Each of them first steps aside under a hidden name, and is looked at once more
/// there. So what somebody puts in its place at the very last moment stays. If
/// not all of it can be deleted, what is left gets its name back.
///
/// Every folder is opened by its name inside the one above it, and never
/// through a link. So nobody can swap a folder for a link while this is
/// running and have it delete something else.
pub(super) struct Eraser<'a> {
    pub progress: &'a Progress,
    pub errors: Vec<Failure>,
    pub asides: Asides,
}

impl<'a> Eraser<'a> {
    pub fn new(progress: &'a Progress) -> Self {
        Self { progress, errors: Vec::new(), asides: Asides::default() }
    }

    /// `true` if it is gone completely.
    pub fn erase(&mut self, s: &Seen) -> bool {
        let p = &*s.path;
        if self.progress.cancelled() {
            return false;
        }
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
        let mut flags = AtFlags::empty();
        if FileType::from_raw_mode(st.st_mode) == FileType::Directory {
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
        }
        if let Err(e) = unlinkat(dir, name, flags) {
            return self.fail(p, e.into());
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

/// How many items there are, for the progress.
pub(super) fn count<'a>(items: impl Iterator<Item = &'a Path>, progress: &Progress) {
    for p in items {
        if let Ok(m) = std::fs::symlink_metadata(p) {
            super::copy::each_file(p, &m, progress, &mut |_| ());
        }
    }
}
