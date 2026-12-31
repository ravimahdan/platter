//! The last step of a move to another drive: the originals go.
//!
//! This is the one place where a mistake costs somebody the only good version
//! of a file. Some time has passed since it was copied: other files had to be
//! copied too, questions were open, the drive had to write everything. So first
//! all of it is looked at again, on both sides. If anything is not as it was
//! left, nothing is removed at all.
//!
//! What a drive says about its files, such as size and date, is good enough to
//! notice a change, but not to trust a copy: another program can have written to
//! it before we looked the first time. So no original goes before its copy has
//! been read again and is the same, byte for byte, while nobody can write to
//! either of them.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, File};
use std::io;
use std::os::fd::AsFd;
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use super::copy::{cannot_hold, set_times, xattrs};
use super::{Failure, Progress, explain, why};
use crate::core::aside::{Asides, Busy, Hold, name_again};
use crate::core::identity::{Identity, Stamp, at, exact, parent_fd, rounds};
use crate::core::unfinished::{self, temp_name};

const CHANGED: &str = "It was changed after it had been copied, so the original was kept";
const COPY_CHANGED: &str = "Another program has changed or removed its copy, so the original was kept";
const BUSY: &str =
    "Another program has it open and may write to it, so the original was kept. Close it there, then try again";
const COPY_BUSY: &str = "Another program is writing to its copy, so the original was kept";
const ADDED: &str = "Something was added to it while it was being moved. That was left where it is";
pub(super) const STOPPED: &str = "Copied, but stopped before the copy was compared with it. So the original was kept";

/// How far to trust what a drive says about its files.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Says {
    Everything,
    /// Mostly right. If not, comparing the contents settles it.
    Mostly,
    /// Never quite the same twice, as on servers.
    Roughly,
}

impl Says {
    pub fn at(p: &Path) -> Self {
        if exact(p) {
            Self::Everything
        } else if rounds(p) {
            Self::Mostly
        } else {
            Self::Roughly
        }
    }

    fn same(self, was: &Stamp, now: &Stamp) -> bool {
        match self {
            Self::Everything => was.id.same(&now.id),
            _ => was.id.same_sort(&now.id),
        }
    }

    /// As it was, as far as one can tell from here.
    fn as_it_was(self, was: &Stamp, now: &Stamp) -> bool {
        was.untouched(now) || self == Self::Roughly && was.roughly(now)
    }
}

/// Something that has been copied and may be removed at the old place.
pub(super) struct Part {
    /// Its place inside of the item. Empty for the item itself.
    rel: PathBuf,
    from: Stamp,
    to: Stamp,
    /// How many things were in a folder.
    holds: usize,
    /// Both were the same, byte for byte, when they looked like this, and nobody
    /// could write to them.
    compared: bool,
}

/// Does nothing but read, and never through a link or from a pipe.
fn open(p: &Path) -> io::Result<File> {
    fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(p)
}

impl Part {
    pub fn new(rel: PathBuf, from: Stamp, to: Stamp, holds: usize) -> Self {
        Self { rel, from, to, holds, compared: false }
    }

    /// Is the copy still there, with everything in it, and the original still
    /// what was copied? `false` if the original is gone already.
    fn check(&self, src: &Path, dst: &Path, says: (Says, Says)) -> Result<bool, String> {
        let there = match Stamp::at(dst) {
            Ok(s) => s,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(COPY_CHANGED.into()),
            Err(e) => return Err(format!("Its copy cannot be looked at, so the original was kept: {}", why(&e))),
        };
        let here = match Stamp::at(src) {
            Ok(s) => s,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(why(&e)),
        };
        if !says.1.same(&self.to, &there) {
            return Err(COPY_CHANGED.into());
        }
        if !says.0.same(&self.from, &here) {
            return Err(CHANGED.into());
        }
        if self.from.id.is_dir() {
            return Ok(true);
        }
        if there.len != self.to.len {
            return Err(COPY_CHANGED.into());
        }
        if !self.from.alike(&here) {
            return Err(CHANGED.into());
        }
        Ok(true)
    }

    /// Read both, and see whether they are the same.
    fn compare(&mut self, src: &Path, dst: &Path, says: (Says, Says), progress: &Progress) -> Result<(), String> {
        if self.from.id.is_dir() {
            return Ok(());
        }
        if fs::symlink_metadata(src).is_ok_and(|m| m.is_symlink()) {
            return match (fs::read_link(src), fs::read_link(dst)) {
                (Ok(a), Ok(b)) if a == b => Ok(()),
                _ => Err(COPY_CHANGED.into()),
            };
        }
        let not =
            |e: io::Error| format!("It could not be compared with its copy, so the original was kept: {}", why(&e));
        let (a, b) = (open(src).map_err(not)?, open(dst).map_err(not)?);
        let pair = Pair::new(&a, &b, says)?;
        let (here, there) = pair.stamps().map_err(not)?;
        // Of the files that are open now.
        if !says.0.same(&self.from, &here) || !self.from.alike(&here) {
            return Err(CHANGED.into());
        }
        pair.compare(progress)?;
        if !pair.quiet(&here, &there) {
            return Err(COPY_CHANGED.into());
        }
        self.compared = pair.held() && says == (Says::Everything, Says::Everything);
        (self.from, self.to) = (here, there);
        Ok(())
    }

    /// Remove the original. `names`: files with several names of which one has
    /// been removed here, and when. That changes the others too.
    fn remove(
        &self,
        src: &Path,
        dst: &Path,
        says: (Says, Says),
        progress: &Progress,
        asides: &mut Asides,
        names: &mut HashMap<Identity, (i64, i64)>,
    ) -> Result<(), String> {
        if !self.from.id.is_dir() {
            let gone = give_up(src, dst, (&self.from, &self.to), self.compared, says, progress, asides)?;
            if let Some(touched) = gone {
                names.insert(self.from.id, touched);
            }
            return Ok(());
        }
        // Looked at first, so that it does not even step aside for nothing.
        if fs::read_dir(src).is_ok_and(|mut d| d.next().is_some()) {
            return Err(ADDED.into());
        }
        let id = Identity::at(src).ok().filter(|i| says.0 != Says::Everything && i.same_sort(&self.from.id));
        let r = asides.take(src, &id.unwrap_or(self.from.id), None).and_then(|a| asides.remove(a));
        r.map_err(|e| if e.kind() == io::ErrorKind::DirectoryNotEmpty { ADDED.into() } else { not_removed(&e) })
    }
}

fn not_removed(e: &io::Error) -> String {
    format!("Copied, but the original could not be removed: {}", explain(e))
}

/// An original and its copy, both open, and held if the drives can do that.
struct Pair<'a> {
    a: &'a File,
    b: &'a File,
    holds: (Hold<'a>, Hold<'a>),
    says: (Says, Says),
}

impl<'a> Pair<'a> {
    fn new(a: &'a File, b: &'a File, says: (Says, Says)) -> Result<Self, String> {
        let hold = |f, s: Says| Hold::new(f, s != Says::Roughly);
        let one = hold(a, says.0).map_err(|Busy| BUSY)?;
        let two = hold(b, says.1).map_err(|Busy| COPY_BUSY)?;
        Ok(Self { a, b, holds: (one, two), says })
    }

    fn held(&self) -> bool {
        self.holds.0.is_held() && self.holds.1.is_held()
    }

    fn stamps(&self) -> io::Result<(Stamp, Stamp)> {
        Ok((Stamp::of(&self.a.metadata()?), Stamp::of(&self.b.metadata()?)))
    }

    fn compare(&self, progress: &Progress) -> Result<(), String> {
        let go_on = || {
            if progress.cancel.load(Relaxed) {
                Err(STOPPED)
            } else if !self.holds.0.quiet() {
                Err(BUSY)
            } else if !self.holds.1.quiet() {
                Err(COPY_BUSY)
            } else {
                Ok(())
            }
        };
        let mut step = || {
            progress.checked.fetch_add(STEP as u64, Relaxed);
            go_on().map_err(io::Error::other)
        };
        match same_data(self.a, self.b, &mut step) {
            Ok(true) => Ok(()),
            Ok(false) => Err(COPY_CHANGED.into()),
            Err(e) if e.raw_os_error().is_none() && go_on().is_err() => Err(e.to_string()),
            Err(e) => Err(format!("It could not be compared with its copy, so the original was kept: {}", why(&e))),
        }
    }

    /// Has nobody done anything to the contents of either, or wants to? The
    /// original may have got another name.
    fn quiet(&self, here: &Stamp, there: &Stamp) -> bool {
        self.holds.0.quiet() && self.stamps().is_ok_and(|(a, _)| here.alike(&a)) && self.copy_quiet(there)
    }

    /// Size and date of a copy on a server can be right although somebody has
    /// written to it. If it was touched at all, only another look into it tells.
    fn copy_quiet(&self, there: &Stamp) -> bool {
        let same = |now: Stamp| {
            there.untouched(&now) || self.says.1.as_it_was(there, &now) && self.compare(&Progress::default()).is_ok()
        };
        self.holds.1.quiet() && self.b.metadata().is_ok_and(|m| same(Stamp::of(&m)))
    }

    /// The same once the original has no name any more. FAT and exFAT give it the
    /// date of that moment, and some servers do not know it any longer. So there,
    /// if nobody could be kept from writing to it, it is compared once more.
    fn quiet_after(&self, here: &Stamp, there: &Stamp) -> bool {
        let same = || match self.a.metadata().map(|m| Stamp::of(&m)) {
            Ok(a) if here.alike(&a) => true,
            Ok(a) if self.says.0 != Says::Everything && a.len == here.len => {
                self.holds.0.is_held() || self.compare(&Progress::default()).is_ok()
            }
            Ok(_) => false,
            Err(_) => self.says.0 != Says::Everything,
        };
        self.holds.0.quiet() && self.copy_quiet(there) && same()
    }
}

/// Let an original go of which there is a copy. In the end there is always one
/// of them with all of the contents, whatever other programs do meanwhile:
///
/// * Nobody can write to them while they are compared, where the drive can do
///   that. A program that has one open for writing is a reason to stop.
/// * The original is put aside first, so that what comes to its place stays.
/// * It stays open until the copy has been looked at once more after it is gone.
///   If anything was done to the copy at that very moment, the original is
///   written again from what is still open.
///
/// `compared`: they were the same when they looked like this. Says when the
/// original was changed last, if it has other names yet.
pub(super) fn give_up(
    src: &Path,
    dst: &Path,
    was: (&Stamp, &Stamp),
    compared: bool,
    says: (Says, Says),
    progress: &Progress,
    asides: &mut Asides,
) -> Result<Option<(i64, i64)>, String> {
    let (dir, name) = parent_fd(src).map_err(|e| not_removed(&e))?;
    // From here on inside this folder, whatever its name leads to by then.
    let from = at(&dir, name);
    let meta = fs::symlink_metadata(&from).map_err(|e| not_removed(&e))?;
    if meta.is_symlink() {
        let id = Identity::of(&meta);
        if !says.0.same(was.0, &Stamp::of(&meta)) {
            return Err(CHANGED.into());
        }
        let to = fs::read_link(&from).map_err(|e| not_removed(&e))?;
        let fine = || fs::read_link(dst).is_ok_and(|t| t == to);
        let a = asides.take(src, &id, None).map_err(|e| not_removed(&e))?;
        if !fine() {
            return Err(back(asides, a, COPY_CHANGED.into()));
        }
        asides.remove(a).map_err(|e| not_removed(&e))?;
        if !fine() {
            let again = std::os::unix::fs::symlink(&to, &from);
            return Err(again.map_or_else(|e| lost_copy(&e), |()| COPY_CHANGED.into()));
        }
        return Ok(None);
    }
    let not = |e: io::Error| format!("It could not be compared with its copy, so the original was kept: {}", why(&e));
    let a = open(&from).map_err(not)?;
    let b = open(dst).map_err(|e| if e.kind() == io::ErrorKind::NotFound { COPY_CHANGED.into() } else { not(e) })?;
    let pair = Pair::new(&a, &b, says)?;
    let (here, there) = pair.stamps().map_err(not)?;
    if !says.0.same(was.0, &here) || !was.0.alike(&here) {
        return Err(CHANGED.into());
    }
    if !says.1.same(was.1, &there) || was.1.len != there.len {
        return Err(COPY_CHANGED.into());
    }
    let known = compared && pair.held() && was.0.untouched(&here) && was.1.untouched(&there);
    let aside = asides.take(src, &here.id, None).map_err(|e| not_removed(&e))?;
    // What was opened is what has been put aside.
    if !says.0.same(&here, &Stamp::at(&aside.at()).unwrap_or(here)) {
        return Err(back(asides, aside, CHANGED.into()));
    }
    if !known && let Err(msg) = pair.compare(progress) {
        return Err(back(asides, aside, msg));
    }
    let extras = xattrs(&aside.at(), b"").unwrap_or_default();
    let kept = a.metadata().map_err(|e| not_removed(&e));
    // The copy, under its name, and nobody at it.
    let named = || Stamp::at(dst).is_ok_and(|now| says.1.as_it_was(&there, &now));
    if kept.is_err() || !pair.quiet(&here, &there) || !named() {
        return Err(back(asides, aside, COPY_CHANGED.into()));
    }
    asides.remove(aside).map_err(|e| not_removed(&e))?;
    if pair.quiet_after(&here, &there) && named() {
        return Ok(a.metadata().ok().filter(|m| m.nlink() > 0).map(|m| (m.ctime(), m.ctime_nsec())));
    }
    // Somebody was at it in the very moment it went.
    match write_again(&a, &kept?, &dir, name, &extras) {
        Ok(n) if n == name => {
            Err("Another program changed its copy at the last moment, so the original was put back".into())
        }
        Ok(n) => Err(format!(
            "Another program changed its copy at the last moment, so the original was put back. It is called “{}” now",
            n.to_string_lossy()
        )),
        // Whoever waits to write has not done so yet, so all of it is there.
        Err(e) if there.untouched(&Stamp::at(dst).unwrap_or(here)) => {
            log::warn!("an original could not be written again: {e}");
            Ok(None)
        }
        Err(e) => Err(lost_copy(&e)),
    }
}

fn lost_copy(e: &io::Error) -> String {
    format!(
        "Another program changed its copy at the last moment, and the original could not be put back: {}. Look at the copy before you rely on it",
        why(e)
    )
}

fn back(asides: &mut Asides, a: crate::core::aside::Aside, msg: String) -> String {
    let name = a.hidden().to_os_string();
    match asides.back(a) {
        Ok(_) => msg,
        Err(e) => {
            log::warn!("{name:?} is still aside");
            format!("{msg}. {e}")
        }
    }
}

/// Make a file again whose last name is gone, from what is still open. `meta`:
/// how it was. Says what it is called.
fn write_again(
    f: &File,
    meta: &fs::Metadata,
    dir: &std::os::fd::OwnedFd,
    name: &std::ffi::OsStr,
    extras: &[(OsString, Vec<u8>)],
) -> io::Result<OsString> {
    let temp = temp_name(Path::new(name)).into_os_string();
    let hidden = at(dir, &temp);
    let id = unfinished::new_file(&hidden, 0o600, |to| {
        if rustix::fs::ioctl_ficlone(to.as_fd(), f.as_fd()).is_err() {
            let mut n = 0;
            let mut buf = vec![0u8; 1 << 20];
            loop {
                match f.read_at(&mut buf, n) {
                    Ok(0) => break,
                    Ok(k) => {
                        to.write_all_at(&buf[..k], n)?;
                        n += k as u64;
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => return Err(e),
                }
            }
        }
        for (name, val) in extras {
            // Some belong to the system, which has given it new ones already.
            let _ = rustix::fs::lsetxattr(&hidden, &**name, val, rustix::fs::XattrFlags::empty());
        }
        let r = to.set_permissions(meta.permissions()).and_then(|()| set_times(to, meta));
        r.or_else(|e| if cannot_hold(&e, false) { Ok(()) } else { Err(e) })?;
        to.sync_all()
    })?;
    let mut called = name.to_os_string();
    for _ in 0..100 {
        match name_again(dir, &temp, &called, id.is_dir()) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                called = super::free_name(&at(dir, name)).file_name().unwrap_or(name).into();
            }
            r => return r.map(|()| called),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// A finished copy whose original is still there.
pub(super) struct Original {
    pub from: PathBuf,
    pub dest: PathBuf,
    /// The folder it was to go into, for trying again.
    pub into: PathBuf,
    /// The copy, if it is certain which one that is.
    pub id: Option<Identity>,
    /// How the copy looked when it had got its name.
    pub placed: Option<Stamp>,
    /// It has taken the place of something that is in the Trash now.
    pub replaced: bool,
    /// With everything in a folder before the folder.
    pub parts: Vec<Part>,
}

fn inside(top: &Path, rel: &Path) -> PathBuf {
    // Not with a slash at the end, which would lead through a link.
    if rel.as_os_str().is_empty() { top.into() } else { top.join(rel) }
}

impl Original {
    fn says(&self) -> (Says, Says) {
        (Says::at(&self.from), Says::at(&self.dest))
    }

    /// How much there is to compare.
    pub fn size(&self) -> u64 {
        self.parts.iter().filter(|p| !p.from.id.is_dir()).map(|p| p.from.len).sum()
    }

    /// Is it still where it was?
    pub fn is_there(&self) -> bool {
        let last = self.parts.last().map(|p| p.from.id);
        last.is_some_and(|id| id.still_at(&self.from).unwrap_or(false))
    }

    /// Is all of it still there as it was copied, so that the copy can go
    /// instead? Not if anything was done to that, or if it has replaced something.
    pub fn is_whole(&self) -> bool {
        let says = self.says();
        let copy = |p: &Part, dst: &Path| {
            let now = Stamp::at(dst);
            now.is_ok_and(|now| match &self.placed {
                Some(was) if p.rel.as_os_str().is_empty() => {
                    was.alike(&p.to) && if says.1 == Says::Everything { was.untouched(&now) } else { was.alike(&now) }
                }
                Some(_) => p.to.alike(&now),
                None => false,
            })
        };
        !self.replaced
            && self.is_there()
            && self.parts.iter().all(|p| {
                let (src, dst) = (inside(&self.from, &p.rel), inside(&self.dest, &p.rel));
                p.check(&src, &dst, says) == Ok(true) && (p.from.id.is_dir() || copy(p, &dst))
            })
    }

    /// How everything in the copy was left.
    pub fn made(&self) -> impl Iterator<Item = (PathBuf, Stamp)> + use<> {
        let all: Vec<_> = self.parts.iter().map(|p| (p.rel.clone(), p.to)).collect();
        all.into_iter()
    }

    /// What speaks against removing it. Removes nothing yet.
    pub fn check(&mut self, progress: &Progress) -> Vec<Failure> {
        let says = self.says();
        // A single file is compared right before it goes. Of a folder nothing
        // goes before all of it is known to be good.
        let many = self.parts.len() > 1;
        let mut bad = Vec::new();
        for p in &mut self.parts {
            if progress.cancelled() {
                return vec![(self.from.clone(), STOPPED.into())];
            }
            let (src, dst) = (inside(&self.from, &p.rel), inside(&self.dest, &p.rel));
            let mut r = p.check(&src, &dst, says);
            if p.from.id.is_dir() && r == Ok(true) {
                let now = fs::read_dir(&src).map(|d| d.count());
                if now.is_ok_and(|n| n > p.holds) {
                    r = Err("Something was added to it while it was being moved, so all of it was kept".into());
                }
            }
            if many && r == Ok(true) {
                progress.say(&src);
                r = p.compare(&src, &dst, says, progress).map(|()| true);
            }
            match r {
                Err(msg) if msg == STOPPED => return vec![(self.from.clone(), msg)],
                Err(msg) => bad.push((src, msg)),
                Ok(_) => {}
            }
        }
        bad
    }

    /// Remove it, piece by piece, each one only if it is still as it should be.
    /// Says what is left, and why.
    pub fn remove(&mut self, progress: &Progress, asides: &mut Asides) -> Vec<Failure> {
        let says = self.says();
        let mut names = HashMap::new();
        let mut left: Vec<Failure> = Vec::new();
        for p in &mut self.parts {
            let (src, dst) = (inside(&self.from, &p.rel), inside(&self.dest, &p.rel));
            if let Some(t) = names.get(&p.from.id) {
                p.from.touched = *t;
            }
            let r = match p.check(&src, &dst, says) {
                Ok(true) => p.remove(&src, &dst, says, progress, asides, &mut names),
                Ok(false) => Ok(()),
                Err(e) => Err(e),
            };
            if let Err(msg) = r {
                // The folders above a problem are not empty either, which needs
                // no further explanation.
                if !(p.from.id.is_dir() && left.iter().any(|f| f.0.starts_with(&src))) {
                    left.push((src, msg));
                }
            }
        }
        left
    }
}

/// So much is compared at a time.
const STEP: usize = 1 << 20;

/// Compare two files byte by byte. `go_on` can end it early.
pub(super) fn same_data(a: &File, b: &File, go_on: &mut dyn FnMut() -> io::Result<()>) -> io::Result<bool> {
    let (mut x, mut y) = (vec![0u8; STEP], vec![0u8; STEP]);
    let mut at = 0;
    loop {
        go_on()?;
        let n = match a.read_at(&mut x, at) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            r => r?,
        };
        if n == 0 {
            return Ok(b.read_at(&mut y[..1], at)? == 0);
        }
        match b.read_exact_at(&mut y[..n], at) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
            r => r?,
        }
        if x[..n] != y[..n] {
            return Ok(false);
        }
        at += n as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_all_of_it() {
        let d = tempfile::tempdir().unwrap();
        let put = |n: &str, b: &[u8]| {
            fs::write(d.path().join(n), b).unwrap();
            d.path().join(n)
        };
        let big = vec![7u8; (2 << 20) + 5];
        let mut other = big.clone();
        *other.last_mut().unwrap() = 8;
        let (a, b, c) = (put("a", &big), put("b", &big), put("c", &other));
        let (short, none) = (put("short", &big[..big.len() - 1]), put("none", b""));
        let same = |a: &Path, b: &Path| same_data(&open(a).unwrap(), &open(b).unwrap(), &mut || Ok(())).unwrap();
        assert!(same(&a, &b) && same(&none, &none));
        for x in [&c, &short, &none] {
            assert!(!same(&a, x) && !same(x, &a), "{x:?}");
        }
        std::os::unix::fs::symlink("a", d.path().join("l")).unwrap();
        assert!(open(&d.path().join("l")).is_err(), "never through a link");
    }

    #[test]
    fn an_original_goes_only_for_a_true_copy() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        let says = (Says::Everything, Says::Everything);
        let give = |compared| {
            let (a, b) = (Stamp::at(&p("a")).unwrap(), Stamp::at(&p("b")).unwrap());
            let r = give_up(&p("a"), &p("b"), (&a, &b), compared, says, &Progress::default(), &mut Asides::default());
            r.map(drop)
        };
        fs::write(p("a"), "one").unwrap();
        // Just as long, and all the dates are what they were a moment ago.
        fs::write(p("b"), "two").unwrap();
        assert_eq!(give(false).unwrap_err(), COPY_CHANGED);
        assert_eq!(fs::read_to_string(p("a")).unwrap(), "one");
        fs::write(p("b"), "one").unwrap();
        let writer = File::options().append(true).open(p("a")).unwrap();
        if let Err(Busy) = Hold::new(&open(&p("a")).unwrap(), true) {
            assert_eq!(give(false).unwrap_err(), BUSY);
        }
        drop(writer);
        assert!(p("a").exists());
        give(false).unwrap();
        assert!(!p("a").exists() && fs::read_to_string(p("b")).unwrap() == "one");
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 1);
    }

    #[test]
    fn written_again_from_what_is_open() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("f");
        let big: Vec<u8> = (0..3_000_000u32).map(|i| i as u8).collect();
        fs::write(&f, &big).unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(0o640)).unwrap();
        let open = open(&f).unwrap();
        let was = open.metadata().unwrap();
        fs::remove_file(&f).unwrap();
        let (dir, name) = parent_fd(&f).unwrap();
        assert_eq!(write_again(&open, &was, &dir, name, &[]).unwrap(), "f");
        let now = fs::metadata(&f).unwrap();
        assert_eq!((now.mode(), now.mtime(), now.mtime_nsec()), (was.mode(), was.mtime(), was.mtime_nsec()));
        assert!(fs::read(&f).unwrap() == big);
        // The name is taken by then.
        assert_eq!(write_again(&open, &was, &dir, name, &[]).unwrap(), "f_2");
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 2);
    }
}
