//! Taking away one certain item, and never what has come to its place.
//!
//! Linux removes names, not items: whatever has the name at that moment is gone.
//! To look first and remove then leaves a gap in which somebody can put another
//! item there. So the item first gets a hidden name that nobody else knows. That
//! is a single step, and it can be undone. Then it is looked at once more, at
//! leisure: if it is the wrong one, it gets its name back. Only what is certain
//! is removed, and only under the hidden name.
//!
//! For as long as something is aside, a note says so. If the app is killed in
//! that moment, the next start gives it its old name again.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rustix::fs::{AtFlags, Mode, OFlags, RenameFlags, linkat, openat, renameat, renameat_with, unlinkat};
use rustix::io::Errno;

use super::identity::{Identity, arrived, at, changed, parent_fd};
use super::unfinished::{ASIDE, Note, temp_name};

/// An item under a hidden name, beside where it was.
pub(super) struct Aside {
    dir: OwnedFd,
    name: OsString,
    hidden: OsString,
    path: PathBuf,
    id: Identity,
}

impl Aside {
    pub fn dir(&self) -> BorrowedFd<'_> {
        self.dir.as_fd()
    }
    pub fn hidden(&self) -> &OsStr {
        &self.hidden
    }
    /// A path to it for as long as this is kept.
    pub fn at(&self) -> PathBuf {
        at(&self.dir, &self.hidden)
    }
}

/// What one job has put aside. Mostly nothing, and never more than one item
/// unless something went wrong.
#[derive(Default)]
pub(super) struct Asides {
    note: Option<Note>,
    /// Records of what could not get its name back.
    stuck: Vec<u8>,
}

fn record(path: &Path, hidden: &OsStr, id: &Identity) -> Vec<u8> {
    let to = path.with_file_name(hidden);
    [path.as_os_str().as_bytes(), b"\0", to.as_os_str().as_bytes(), b"\0", id.text().as_bytes(), b"\0"].concat()
}

impl Asides {
    /// Failing to write it down must not stop anything: a full drive is just
    /// the one where things have to be deleted.
    fn say(&mut self, now: &[u8]) {
        if self.note.is_none() {
            self.note = Note::new("aside").ok();
        }
        if let Some(n) = &self.note {
            let _ = n.say(&[ASIDE, &self.stuck, now].concat());
        }
    }

    /// Put exactly this item aside. `within`: the very folder it has to be in.
    pub fn take(&mut self, p: &Path, id: &Identity, within: Option<&Identity>) -> io::Result<Aside> {
        let (dir, name) = parent_fd(p)?;
        if let Some(w) = within
            && !w.is_open(dir.as_fd())?
        {
            return Err(io::Error::other("The folder it was in is another one now, so it was left alone"));
        }
        // Nothing is moved about for what is known to be wrong already. The
        // second look is for drives that make up numbers.
        if !id.same(&Identity::inside(dir.as_fd(), name)?) && !id.still_at(&at(&dir, name))? {
            return Err(changed());
        }
        let hidden = temp_name(p).file_name().unwrap_or_default().to_os_string();
        let path = std::path::absolute(p).unwrap_or_else(|_| p.into());
        self.say(&record(&path, &hidden, id));
        hide(&dir, name, &hidden)?;
        let a = Aside { name: name.into(), dir, hidden, path, id: *id };
        if arrived(&a.at(), id).is_some() {
            return Ok(a);
        }
        // Somebody was quicker. What has been put aside is theirs.
        let was = a.path.clone();
        let now = Identity::at(&a.at())?;
        Err(match self.back(Aside { id: now, ..a }) {
            Ok(p) if p == was => changed(),
            Ok(p) => io::Error::other(format!(
                "Something else is there now, under the same name. What was there shortly before is called “{}” now",
                super::fmt::name(&p)
            )),
            Err(e) => e,
        })
    }

    /// Remove it. If that fails, it gets its name back.
    pub fn remove(&mut self, a: Aside) -> io::Result<()> {
        let flags = if a.id.is_dir() { AtFlags::REMOVEDIR } else { AtFlags::empty() };
        match unlinkat(&a.dir, &*a.hidden, flags) {
            Ok(()) => Ok(()),
            Err(e) => {
                let was = a.path.clone();
                match self.back(a) {
                    Ok(p) if p == was => Err(e.into()),
                    Ok(p) => Err(io::Error::other(format!(
                        "{}. It is called “{}” now, as its name was taken",
                        super::ops::why(&e.into()),
                        super::fmt::name(&p)
                    ))),
                    Err(e) => Err(e),
                }
            }
        }
    }

    /// Give it its name back, or the next one that is free. Says where it is.
    pub fn back(&mut self, a: Aside) -> io::Result<PathBuf> {
        let mut path = a.path.clone();
        let mut name = a.name.clone();
        for _ in 0..100 {
            match name_again(&a.dir, &a.hidden, &name, a.id.is_dir()) {
                Ok(()) => return Ok(path),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    name = super::ops::free_name(&at(&a.dir, &a.name)).file_name().unwrap_or(&a.name).into();
                    path = a.path.with_file_name(&name);
                }
                Err(e) => {
                    // The note stays, so the next start tries once more.
                    self.stuck.extend(record(&a.path, &a.hidden, &a.id));
                    self.say(b"");
                    log::warn!("something is still called {:?}: {e}", a.hidden);
                    return Err(io::Error::other(format!(
                        "It is called “{}” now and could not get its name back: {}. Platter tries again when it starts the next time",
                        a.hidden.to_string_lossy(),
                        super::ops::why(&e)
                    )));
                }
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }
}

impl Drop for Asides {
    fn drop(&mut self) {
        if let Some(n) = self.note.take() {
            if self.stuck.is_empty() {
                n.tear_up();
            } else {
                let _ = n.say(&[ASIDE, &self.stuck].concat());
            }
        }
    }
}

fn no_flag(e: Errno) -> bool {
    matches!(e, Errno::INVAL | Errno::NOSYS | Errno::NOTSUP)
}

/// Nobody can have such a name by chance, so a drive that cannot promise not to
/// replace anything is good enough here.
pub(super) fn hide(dir: &OwnedFd, name: &OsStr, hidden: &OsStr) -> io::Result<()> {
    match renameat_with(dir, name, dir, hidden, RenameFlags::NOREPLACE) {
        Err(e) if no_flag(e) => Ok(renameat(dir, name, dir, hidden)?),
        r => Ok(r?),
    }
}

/// Give something of a hidden name a proper one, without replacing anything.
pub(super) fn name_again(dir: &OwnedFd, hidden: &OsStr, name: &OsStr, folder: bool) -> io::Result<()> {
    match renameat_with(dir, hidden, dir, name, RenameFlags::NOREPLACE) {
        Err(e) if no_flag(e) => {}
        r => return Ok(r?),
    }
    if folder {
        return super::ops::folder_without_flag(&at(dir, hidden), &at(dir, name));
    }
    match linkat(dir, hidden, dir, name, AtFlags::empty()) {
        Ok(()) => return Ok(unlinkat(dir, hidden, AtFlags::empty())?),
        Err(Errno::PERM | Errno::NOTSUP | Errno::NOSYS | Errno::MLINK | Errno::INVAL) => {}
        Err(e) => return Err(e.into()),
    }
    // Neither of both. An empty file takes the name, which fails if somebody has
    // it already, and is replaced at once.
    let new = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    drop(openat(dir, name, new, Mode::RUSR | Mode::WUSR)?);
    Ok(renameat(dir, hidden, dir, name)?)
}

// -------------------------------------------------------- nobody else writes

/// Keeps other programs from changing a file while it is looked at.
///
/// Linux calls this a lease. It is only given while no other program has the
/// file open for writing. Whoever wants to write to it from then on has to wait
/// until it is given back, for 45 seconds at most.
pub(super) enum Hold<'a> {
    Held(&'a File),
    /// The drive has no such thing, or the file belongs to somebody else.
    None,
}

/// Which signal says that somebody waits. The same on every kind of processor,
/// but missing in `libc`.
const F_SETSIG: libc::c_int = 10;

/// Another program has the file open and can write to it at any time.
pub(super) struct Busy;

/// How long to wait for a file that somebody else has open.
const A_MOMENT: Duration = Duration::from_millis(300);

impl<'a> Hold<'a> {
    /// `f` must be open for reading only.
    pub fn new(f: &'a File, exact: bool) -> Result<Self, Busy> {
        // While this app starts another program, that one has for a moment all the
        // files open that are open here, also those that are written to. So a
        // file that was finished just now can look busy. That is over at once.
        let start = Instant::now();
        loop {
            match Self::now(f, exact) {
                Err(Busy) if start.elapsed() < A_MOMENT => std::thread::sleep(Duration::from_millis(2)),
                r => return r,
            }
        }
    }

    fn now(f: &'a File, exact: bool) -> Result<Self, Busy> {
        let fd = f.as_raw_fd();
        // SAFETY: both calls only take numbers. Being told that somebody waits
        // comes as a signal, and this one is ignored unless somebody asks for it.
        let r = unsafe {
            libc::fcntl(fd, F_SETSIG, libc::SIGURG);
            libc::fcntl(fd, libc::F_SETLEASE, libc::F_RDLCK)
        };
        if r == 0 {
            return Ok(Self::Held(f));
        }
        // Some servers always answer like this, which says nothing.
        if exact && io::Error::last_os_error().raw_os_error() == Some(libc::EAGAIN) {
            return Err(Busy);
        }
        Ok(Self::None)
    }

    pub fn is_held(&self) -> bool {
        matches!(self, Self::Held(_))
    }

    /// Has nobody asked to write to it since?
    pub fn quiet(&self) -> bool {
        match self {
            // SAFETY: only asks, and takes no more than the number of the file.
            Self::Held(f) => unsafe { libc::fcntl(f.as_raw_fd(), libc::F_GETLEASE) == libc::F_RDLCK },
            Self::None => true,
        }
    }
}

impl Drop for Hold<'_> {
    fn drop(&mut self) {
        if let Self::Held(f) = self {
            // SAFETY: gives back what was taken above.
            unsafe { libc::fcntl(f.as_raw_fd(), libc::F_SETLEASE, libc::F_UNLCK) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_the_item_that_was_meant_goes() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        let names = || {
            let mut v: Vec<_> = fs::read_dir(d.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
            v.sort();
            v
        };
        fs::write(p("a"), "a").unwrap();
        fs::write(p("b"), "b").unwrap();
        fs::create_dir(p("dir")).unwrap();
        let id = Identity::at(&p("a")).unwrap();
        let mut asides = Asides::default();
        assert!(asides.take(&p("b"), &id, None).is_err());
        assert!(asides.take(&p("a"), &id, Some(&Identity::at(&p("dir")).unwrap())).is_err(), "in another folder");
        assert_eq!(names(), ["a", "b", "dir"]);
        // Somebody takes the name while it is aside.
        let a = asides.take(&p("a"), &id, Some(&Identity::at(d.path()).unwrap())).unwrap();
        assert!(!p("a").exists() && fs::read_to_string(a.at()).unwrap() == "a");
        fs::write(p("a"), "new").unwrap();
        assert_eq!(asides.back(a).unwrap(), p("a_2"));
        assert_eq!(
            (fs::read_to_string(p("a")).unwrap(), fs::read_to_string(p("a_2")).unwrap()),
            ("new".into(), "a".into())
        );
        // A folder that is not empty keeps its name.
        let id = Identity::at(&p("dir")).unwrap();
        fs::write(p("dir/in"), "").unwrap();
        let a = asides.take(&p("dir"), &id, None).unwrap();
        assert_eq!(asides.remove(a).unwrap_err().kind(), io::ErrorKind::DirectoryNotEmpty);
        assert!(p("dir/in").exists());
        fs::remove_file(p("dir/in")).unwrap();
        let a = asides.take(&p("dir"), &id, None).unwrap();
        asides.remove(a).unwrap();
        assert_eq!(names(), ["a", "a_2", "b"]);
    }

    #[test]
    fn nobody_writes_while_it_is_held() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        fs::write(&p, "1").unwrap();
        let f = File::open(&p).unwrap();
        let writer = File::options().append(true).open(&p).unwrap();
        // Not every drive can say so, but none may claim the opposite.
        assert!(!matches!(Hold::new(&f, true), Ok(Hold::Held(_))), "somebody can write to it");
        // One that is about to close it is waited for.
        let soon = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(40));
            drop(writer);
        });
        let Ok(h @ Hold::Held(_)) = Hold::new(&f, true) else {
            return eprintln!("skipped: files cannot be held here");
        };
        soon.join().unwrap();
        assert!(h.quiet());
        let late = std::thread::spawn(move || fs::write(p, "2").unwrap());
        let start = std::time::Instant::now();
        while h.quiet() && start.elapsed().as_secs() < 20 {
            std::thread::yield_now();
        }
        assert!(!h.quiet());
        // It waits, so nothing has changed yet.
        assert_eq!(f.metadata().unwrap().len(), 1);
        assert_eq!(io::read_to_string(&f).unwrap(), "1");
        drop(h);
        late.join().unwrap();
    }
}
