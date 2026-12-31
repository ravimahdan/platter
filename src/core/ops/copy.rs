//! Copying one item, with everything inside it, to a name that is free.

use std::collections::{HashMap, HashSet};
use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Seek, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use super::names::{incomplete, rename_new};
use super::originals::{Part, same_data};
use super::{Failure, Progress, why};
use crate::core::fmt;
use crate::core::identity::{Identity, Stamp, changed, exact, itself};
use crate::core::unfinished::{Copies, NOT_OURS, spoiled};

/// Adds up what there is to do, and finds the largest file. `once`: files that
/// were counted already. One with several names is only copied once where the
/// other names can be made again. `None`: each of them is work.
pub(in crate::core) fn measure(
    p: &Path,
    meta: &Metadata,
    progress: &Progress,
    largest: &mut u64,
    mut once: Option<&mut HashSet<Identity>>,
) {
    each_file(p, meta, progress, &mut |m| {
        *largest = (*largest).max(m.len());
        if m.nlink() < 2 || once.as_mut().is_none_or(|o| o.insert(Identity::of(m))) {
            progress.total_bytes.fetch_add(work(m), Relaxed);
        }
    });
}

/// Counts the items in here, and hands over every file.
pub(in crate::core) fn each_file(p: &Path, meta: &Metadata, items: &Progress, f: &mut impl FnMut(&Metadata)) {
    if items.cancelled() {
        return;
    }
    items.total_items.fetch_add(1, Relaxed);
    if meta.is_dir() {
        if let Ok(rd) = fs::read_dir(p) {
            for e in rd.flatten() {
                if let Ok(m) = e.metadata() {
                    each_file(&e.path(), &m, items, f);
                }
            }
        }
    } else if meta.is_file() {
        f(meta);
    }
}

/// Holes in a sparse file are not copied, so they are not work either.
fn work(meta: &Metadata) -> u64 {
    meta.len().min(meta.blocks() * 512)
}

/// How a copy has turned out.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Copied {
    Whole,
    /// The original has changed meanwhile, so nobody knows which parts of which
    /// version are in it. It must not get the real name.
    Unsure,
}

/// The first copy of a file that has several names.
struct First {
    /// The original, as it was then.
    from: Stamp,
    /// The copy, as it was left.
    to: Stamp,
    /// Which item it is a part of, by its place in `roots`, and where in there.
    root: usize,
    rel: PathBuf,
}

pub(super) struct Copier<'a> {
    pub progress: &'a Progress,
    /// Problems inside a folder. The rest of the folder is still copied.
    pub errors: Vec<Failure>,
    /// What was copied, but not with everything that belongs to it.
    pub flaws: Vec<Failure>,
    /// What was copied, with everything in a folder before the folder. Only
    /// kept for a move, which removes exactly these and nothing else.
    pub parts: Option<Vec<Part>>,
    /// What is not finished yet, so that it can be removed.
    pub copies: Copies,
    /// Files with several names whose work has been counted as done.
    pub spent: HashSet<Identity>,
    /// Files with several names of which one was copied.
    several: HashSet<Identity>,
    /// How many got a copy of their own although another name had one.
    pub apart: u64,
    /// Where the copies of such files are, so that the other names can lead to
    /// the same copy and not to another one.
    links: HashMap<Identity, First>,
    /// What was copied so far, by the name it has now.
    roots: Vec<PathBuf>,
    /// The item, of which everything else is a part.
    item: PathBuf,
    /// Which one that is.
    id: Option<Identity>,
    /// What it is to be called when it is complete.
    called: OsString,
    /// The drive it is copied to keeps rights and dates.
    exact: bool,
    /// How many bytes of this file are still counted as work.
    left: u64,
    /// How the file that is being written was left here. If it looks different
    /// before the next piece is written, somebody else is at it as well.
    last: Option<Stamp>,
    /// For a drive that can be unplugged: write as it goes on.
    steady: Option<Steady>,
}

/// Linux takes in a gigabyte at once and writes it to a slow stick much later.
/// So the bar would be full long before the copy is. This waits for the drive
/// after every few megabytes, so that the bar and the speed are those of the
/// drive, and "Stop" is heard soon.
struct Steady {
    /// Written since the last time.
    new: u64,
    /// How much may come together. It follows the speed of the drive.
    most: u64,
}

impl Steady {
    const LEAST: u64 = 4 << 20;
    const MOST: u64 = 256 << 20;

    fn wrote(&mut self, n: u64, to: &File) {
        self.new += n;
        if self.new < self.most {
            return;
        }
        self.new = 0;
        let begun = std::time::Instant::now();
        // Of the whole drive, as many small files add up too. What goes wrong is
        // said at the end, where all of it is written and asked about once more.
        let _ = rustix::fs::syncfs(to);
        self.took(begun.elapsed());
    }

    fn took(&mut self, t: std::time::Duration) {
        self.most = match t.as_millis() {
            0..100 => self.most * 2,
            700.. => self.most / 2,
            _ => self.most,
        }
        .clamp(Self::LEAST, Self::MOST);
    }
}

pub(super) const CANCELLED: &str = "cancelled";
pub(super) const SKIPPED: &str = "Skipped, as you asked";
const COPY_CHANGED: &str = "Another program changed or removed the copy of this before all of it was finished. Look at the copy before you rely on it";

impl<'a> Copier<'a> {
    pub fn new(progress: &'a Progress, moving: bool, steady: bool) -> Self {
        Self {
            steady: steady.then_some(Steady { new: 0, most: 16 << 20 }),
            progress,
            errors: Vec::new(),
            flaws: Vec::new(),
            parts: moving.then(Vec::new),
            copies: Copies::default(),
            spent: HashSet::new(),
            several: HashSet::new(),
            apart: 0,
            links: HashMap::new(),
            roots: Vec::new(),
            item: PathBuf::new(),
            id: None,
            called: OsString::new(),
            exact: true,
            left: 0,
            last: None,
        }
    }

    fn fail(&mut self, p: &Path, e: &io::Error) {
        self.errors.push((p.to_path_buf(), why(e)));
    }

    /// Copy an item with all that is in it. Whatever happens, only what was
    /// made here is noted down as ours in `copies`. `called`: the name it gets
    /// when it is complete. `id`: it has to be this one that is copied.
    pub fn copy(&mut self, from: &Path, id: &Identity, to: &Path, called: &OsStr) -> io::Result<Copied> {
        self.item = from.into();
        self.called = called.into();
        self.exact = exact(to);
        self.roots.push(to.into());
        let meta = fs::symlink_metadata(from)?;
        if !id.same(&Identity::of(&meta)) && !id.still_at(from)? {
            return Err(changed());
        }
        self.id = Some(Identity::of(&meta));
        let dir = meta.is_dir();
        self.copies.soon(to);
        let r = self.one(from, to, meta)?;
        // A move compares every byte later on. For a copy, at least what the drive
        // says about the files in it has to be what it said when they were done.
        if dir && self.exact && self.parts.is_none() {
            for rel in self.copies.changed(to) {
                self.flaws.push((from.join(rel), COPY_CHANGED.into()));
            }
        }
        Ok(r)
    }

    /// The last item has got its real name.
    pub fn published(&mut self, dest: &Path) {
        let Some(root) = self.roots.len().checked_sub(1) else { return };
        self.roots[root] = dest.into();
        // For a file, another name counts as a change to it.
        if let Some(f) = self.id.and_then(|id| self.links.get_mut(&id))
            && let Ok(now) = Stamp::at(dest)
            && now.id.same(&f.to.id)
            && now.alike(&f.to)
        {
            (f.to, f.root, f.rel) = (now, root, PathBuf::new());
        }
    }

    /// Something was made. If it is the item itself, it has to be removed should
    /// anything go wrong from here on, with everything else that was made in it.
    fn note(&mut self, from: &Path, to: &Path, is: Stamp) {
        if from == self.item {
            self.copies.begun(to, is, &self.called, Some(from));
        } else {
            self.copies.made(to, is, false);
        }
    }

    fn copied(&mut self, path: &Path, from: Stamp, to: Stamp, holds: usize) {
        if let Some(l) = &mut self.parts {
            let rel = path.strip_prefix(&self.item).unwrap_or(path);
            l.push(Part::new(rel.into(), from, to, holds));
        }
    }

    fn one(&mut self, from: &Path, to: &Path, meta: Metadata) -> io::Result<Copied> {
        if self.progress.cancelled() {
            return Err(io::Error::other(CANCELLED));
        }
        self.progress.say(from);
        let ty = meta.file_type();
        let mut r = Copied::Whole;
        if ty.is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(from)?, to).map_err(|e| match e.kind() {
                // What FAT and exFAT answer, although nobody is forbidden anything.
                io::ErrorKind::PermissionDenied => io::Error::other("This drive cannot hold links"),
                _ => e,
            })?;
            let made = Stamp::at(to)?;
            self.note(from, to, made);
            self.copied(from, Stamp::of(&meta), made, 0);
        } else if ty.is_dir() {
            self.copy_folder(from, to, &meta)?;
        } else if ty.is_file() {
            r = self.copy_file(from, to, &Identity::of(&meta))?;
        } else if ty.is_fifo() || ty.is_socket() || ty.is_block_device() || ty.is_char_device() {
            return Err(io::Error::other("Devices, pipes and sockets are not copied"));
        }
        self.progress.done_items.fetch_add(1, Relaxed);
        Ok(r)
    }

    fn copy_folder(&mut self, from: &Path, to: &Path, meta: &Metadata) -> io::Result<()> {
        // Closed to others until it has the rights of the original.
        fs::DirBuilder::new().mode(0o700).create(to)?;
        self.note(from, to, Stamp::at(to)?);
        let mut holds = 0;
        // Those that cannot keep their name, and why.
        let mut odd = Vec::new();
        for e in fs::read_dir(from)? {
            let e = match e {
                Ok(e) => e,
                Err(e) => {
                    self.fail(from, &e);
                    continue;
                }
            };
            holds += 1;
            let (src, at) = (e.path(), to.join(e.file_name()));
            match fs::symlink_metadata(&src).and_then(|m| self.one(&src, &at, m)) {
                Ok(Copied::Whole) => {}
                Ok(Copied::Unsure) => odd.push((src, at, None)),
                Err(e) if self.progress.cancelled() || is_full(&e) => return Err(e),
                // It was made here and is still there, as others have changed it.
                Err(e) if self.copies.knows(&at) => odd.push((src, at, Some(e))),
                Err(e) => self.fail(&src, &e),
            }
        }
        // The names in here came from this path. They are of this folder only if
        // no other one has taken its place.
        if Identity::of(meta).still_at(from).is_ok_and(|same| !same) {
            return Err(changed());
        }
        // Now that all others have theirs, no other name is taken away by this.
        for (src, at, e) in odd {
            let kept = incomplete(&at);
            let msg = match (rename_new(&at, &kept), e) {
                (Ok(()), None) => {
                    if let Ok(is) = Stamp::at(&kept) {
                        self.copies.made(&kept, is, false);
                    }
                    self.copies.forget(&at);
                    changed_meanwhile(&kept)
                }
                (Ok(()), Some(e)) => {
                    self.copies.forget(&at);
                    format!("{}. {NOT_OURS}, as “{}”", why(&e), fmt::name(&kept))
                }
                (Err(e), None) => {
                    let _ = self.copies.discard(&at);
                    why(&e)
                }
                (Err(_), Some(e)) => why(&e),
            };
            self.errors.push((src, msg));
        }
        // Opened first, as its rights may shut us out.
        match File::open(to) {
            Ok(d) => self.dress(from, to, &d, meta),
            Err(e) => self.flaws.push((from.into(), format!("Its rights and date could not be copied: {}", why(&e)))),
        }
        let made = Stamp::at(to)?;
        self.copies.made(to, made, false);
        self.copied(from, Stamp::of(meta), made, holds);
        Ok(())
    }

    fn copy_file(&mut self, from: &Path, to: &Path, id: &Identity) -> io::Result<Copied> {
        let mut src = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(from)?;
        // Of the file that is open now, whatever was there before.
        let meta = src.metadata()?;
        let same = |now: &Identity| id.same(now) || !self.exact && id.same_sort(now);
        if !meta.is_file() || !same(&Identity::of(&meta)) && !id.still_at(from).unwrap_or(false) {
            return Err(io::Error::other("Another program has just replaced it"));
        }
        if self.other_name(from, to, &meta) {
            return Ok(Copied::Whole);
        }
        let mut dst = fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(to)?;
        let begun = Stamp::of(&dst.metadata()?);
        self.last = Some(begun);
        self.note(from, to, begun);
        let r = self.fill(from, to, &mut src, &mut dst, &meta);
        if r.is_ok() && meta.nlink() > 1 && !self.several.insert(Identity::of(&meta)) {
            self.apart += 1;
        }
        if r.is_err() {
            drop(dst);
            // Half a file must not look like a whole one. What others have done
            // to it is not ours to remove, though.
            if let Some(l) = self.last {
                self.copies.sealed(to, l);
            }
            if from != self.item {
                let _ = self.copies.discard(to);
            }
        }
        r
    }

    /// If this file was copied already under another name, give that copy this
    /// name too, as it is with the originals. `false`: it has to be copied.
    ///
    /// Only where a drive says enough to know that the copy is as it was left.
    fn other_name(&mut self, from: &Path, to: &Path, meta: &Metadata) -> bool {
        let Some(f) = self.links.get_mut(&Identity::of(meta)) else { return false };
        let is = Stamp::of(meta);
        if !self.exact || !f.from.untouched(&is) {
            return false;
        }
        let top = &self.roots[f.root];
        let first = if f.rel.as_os_str().is_empty() { top.clone() } else { top.join(&f.rel) };
        let link = || -> io::Result<Stamp> {
            // The very file that is looked at gets the name, whatever is under
            // the old one by then.
            let look = fs::OpenOptions::new().read(true).custom_flags(libc::O_PATH | libc::O_NOFOLLOW).open(first)?;
            if !f.to.untouched(&Stamp::of(&look.metadata()?)) {
                return Err(changed());
            }
            let flags = rustix::fs::AtFlags::SYMLINK_FOLLOW;
            rustix::fs::linkat(rustix::fs::CWD, itself(&look), rustix::fs::CWD, to, flags)?;
            f.to = Stamp::of(&look.metadata()?);
            Ok(f.to)
        };
        let Ok(now) = link() else { return false };
        self.last = Some(now);
        self.note(from, to, now);
        self.copied(from, is, now, 0);
        true
    }

    fn fill(&mut self, from: &Path, to: &Path, src: &mut File, dst: &mut File, meta: &Metadata) -> io::Result<Copied> {
        let flaws = self.flaws.len();
        let several = self.exact && meta.nlink() > 1;
        // Counted already with another name of it, but has to be copied again.
        self.left = if several && !self.spent.insert(Identity::of(meta)) { 0 } else { work(meta) };
        // On btrfs, XFS and bcachefs this shares the data: instant, no space.
        if meta.len() == 0 || rustix::fs::ioctl_ficlone(&*dst, &*src).is_err() {
            self.copy_data(src, dst, meta)?;
        } else {
            self.seal(dst)?;
        }
        // Keep the total exact even if the file changed size while copying.
        self.progress.done_bytes.fetch_add(std::mem::take(&mut self.left), Relaxed);
        let was = Stamp::of(meta);
        let same = self.unchanged(from, src, dst, &was)?;
        // Files in /proc and /sys say they are empty and are not.
        if same.is_some() && meta.len() > 0 && dst.metadata()?.len() != meta.len() {
            return Err(io::Error::other("Not all of it could be read"));
        }
        // The last moment to stop: from here on it is a finished copy.
        if self.progress.cancelled() {
            return Err(io::Error::other(CANCELLED));
        }
        self.ours(dst)?;
        self.dress(from, to, dst, meta);
        let made = self.seal(dst)?;
        self.note_again(from, to, made);
        let Some(now) = same else { return Ok(Copied::Unsure) };
        self.copied(from, now, made, 0);
        if several && self.flaws.len() == flaws {
            let rel = from.strip_prefix(&self.item).unwrap_or(from).to_path_buf();
            self.links.insert(now.id, First { from: now, to: made, root: self.roots.len() - 1, rel });
        }
        Ok(Copied::Whole)
    }

    fn note_again(&mut self, from: &Path, to: &Path, is: Stamp) {
        // The item itself is about to get its name, which is the end of it.
        self.copies.made(to, is, from == self.item);
    }

    /// This is how it looks after something was written to it here.
    fn seal(&mut self, dst: &File) -> io::Result<Stamp> {
        let now = Stamp::of(&dst.metadata()?);
        self.last = Some(now);
        Ok(now)
    }

    /// Has nobody else written to it since? Then it is no copy any more, and
    /// what they wrote must not be written over.
    fn ours(&self, dst: &File) -> io::Result<()> {
        match &self.last {
            Some(l) if self.exact && !l.untouched(&Stamp::of(&dst.metadata()?)) => Err(spoiled()),
            _ => Ok(()),
        }
    }

    /// Is the original still what it was when copying it began? If so, how it
    /// looks now.
    fn unchanged(&self, from: &Path, src: &File, dst: &File, was: &Stamp) -> io::Result<Option<Stamp>> {
        let now = Stamp::of(&src.metadata()?);
        if !was.alike(&now) {
            return Ok(None);
        }
        match was.id.still_at(from) {
            // Another one has its place now, which is how most programs save.
            Ok(false) => return Ok(None),
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            // Deleted meanwhile. All of it has been read, so keep it.
            _ => {}
        }
        // Its rights may have been changed, or it was edited and then given the
        // old date again.
        let mut go_on = || if self.progress.cancelled() { Err(io::Error::other(CANCELLED)) } else { Ok(()) };
        let same = was.untouched(&now) || same_data(src, dst, &mut go_on)?;
        Ok(same.then_some(now))
    }

    /// Give a copy the rights, dates, tags and comments of the original. What
    /// the drive cannot hold is left out; everything else that goes wrong is said.
    fn dress(&mut self, from: &Path, to: &Path, made: &File, meta: &Metadata) {
        let mut bad = Vec::new();
        let mut check = |what: &'static str, r: io::Result<()>| {
            if let Err(e) = r
                && !cannot_hold(&e, self.exact)
            {
                bad.push(format!("{what}: {}", why(&e)));
            }
        };
        check("its tags and comments", copy_xattrs(from, to, b"user."));
        // Not before, because something read-only could not have been filled. The
        // list comes first: the usual rights of a file that has one say more than
        // its group may do, and would let the group in until the list is there.
        check("its permissions for certain users", copy_xattrs(from, to, b"system.posix_acl_"));
        check("its permissions", made.set_permissions(fs::Permissions::from_mode(mode_for(meta))));
        check("its date", set_times(made, meta));
        if !bad.is_empty() {
            self.flaws.push((from.into(), format!("Copied, but without {}", bad.join(", and "))));
        }
    }

    fn written(&mut self, n: u64, to: &File) {
        if let Some(s) = &mut self.steady {
            s.wrote(n, to);
        }
        self.moved(n);
    }

    fn moved(&mut self, n: u64) {
        self.expect(n);
        self.left -= n;
        self.progress.done_bytes.fetch_add(n, Relaxed);
    }

    /// There are at least this many bytes to copy yet, more than it looked like.
    fn expect(&mut self, n: u64) {
        if n > self.left {
            self.progress.total_bytes.fetch_add(n - self.left, Relaxed);
            self.left = n;
        }
    }

    /// Stopped, or told to leave this file out?
    fn go_on(&self) -> io::Result<()> {
        if self.progress.cancelled() {
            return Err(io::Error::other(CANCELLED));
        }
        if self.progress.skip.swap(false, Relaxed) {
            return Err(io::Error::other(SKIPPED));
        }
        Ok(())
    }

    fn copy_data(&mut self, src: &mut File, dst: &mut File, meta: &Metadata) -> io::Result<()> {
        use rustix::fs::{SeekFrom, seek};
        use rustix::io::Errno;
        let len = meta.len();
        let first = if meta.blocks() * 512 < len { seek(&*src, SeekFrom::Data(0)) } else { Err(Errno::INVAL) };
        // No data at all, and no space in use: one large hole.
        let empty = first == Err(Errno::NXIO) && meta.blocks() == 0;
        if first.is_ok() || empty {
            // Sparse, like most virtual machine disks: copy only the real data.
            let mut at = 0u64;
            while at < len && !empty {
                let start = match seek(&*src, SeekFrom::Data(at)) {
                    Ok(s) => s,
                    Err(Errno::NXIO) => break, // Only a hole is left.
                    Err(e) => return Err(e.into()),
                };
                let end = match seek(&*src, SeekFrom::Hole(start)) {
                    Ok(e) => e,
                    Err(Errno::NXIO) => break, // It has just been cut off.
                    Err(e) => return Err(e.into()),
                };
                self.expect(end - start);
                self.copy_range(src, dst, start, end - start)?;
                at = end;
            }
            self.ours(dst)?;
            dst.set_len(len)?;
            self.seal(dst)?;
            return Ok(());
        }
        // Some drives do not say how much of a file is in use.
        self.expect(len);
        // Empty-looking files in /proc and /sys have a size of 0 but contents.
        self.copy_range(src, dst, 0, u64::MAX)
    }

    /// Copy `count` bytes from `start`, or up to the end of the file.
    fn copy_range(&mut self, src: &mut File, dst: &mut File, start: u64, count: u64) -> io::Result<()> {
        const STEP: usize = 8 << 20;
        let mut left = count;
        let (mut a, mut b) = (start, start);
        // Let the kernel move the data without passing it through this program.
        loop {
            if left == 0 {
                return Ok(());
            }
            self.go_on()?;
            self.ours(dst)?;
            match rustix::fs::copy_file_range(&*src, Some(&mut a), &*dst, Some(&mut b), STEP.min(left as usize)) {
                Ok(0) => break,
                Ok(n) => {
                    left -= n as u64;
                    self.seal(dst)?;
                    self.written(n as u64, dst);
                }
                Err(e) if a == start => {
                    use rustix::io::Errno;
                    if matches!(e, Errno::NOSPC | Errno::DQUOT | Errno::IO | Errno::FBIG) {
                        return Err(e.into());
                    }
                    break; // Not supported between these drives.
                }
                Err(e) => return Err(e.into()),
            }
        }
        // Plain read and write, which also covers anything the kernel left.
        src.seek(io::SeekFrom::Start(a))?;
        dst.seek(io::SeekFrom::Start(b))?;
        let mut buf = vec![0u8; 1 << 20];
        while left > 0 {
            self.go_on()?;
            let want = buf.len().min(left as usize);
            let n = match src.read(&mut buf[..want]) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            self.ours(dst)?;
            dst.write_all(&buf[..n])?;
            self.seal(dst)?;
            left -= n as u64;
            self.written(n as u64, dst);
        }
        Ok(())
    }
}

/// Said about a copy of a file that was written to at the same time.
pub(super) fn changed_meanwhile(kept: &Path) -> String {
    format!(
        "Another program changed it while it was being copied, so the copy may not be complete. It is called “{}”",
        fmt::name(kept)
    )
}

/// Does this error only say that the drive has no such thing? What Linux
/// drives can hold must work there.
pub(super) fn cannot_hold(e: &io::Error, exact: bool) -> bool {
    match e.raw_os_error() {
        Some(libc::EOPNOTSUPP | libc::ENOSYS | libc::ENOTTY) => true,
        Some(libc::EPERM | libc::EACCES | libc::EINVAL) => !exact,
        _ => false,
    }
}

pub(super) fn set_times(f: &File, meta: &Metadata) -> io::Result<()> {
    let t = fs::FileTimes::new();
    let t = match (meta.accessed(), meta.modified()) {
        (Ok(a), Ok(m)) => t.set_accessed(a).set_modified(m),
        (_, Ok(m)) => t.set_modified(m),
        _ => return Ok(()),
    };
    f.set_times(t)
}

/// The rights for a copy. A program that runs with the rights of its owner
/// must not become one that runs with ours.
fn mode_for(meta: &Metadata) -> u32 {
    let ours = meta.uid() == rustix::process::geteuid().as_raw();
    meta.mode() & if ours { 0o7777 } else { 0o1777 }
}

/// Tags, comments, download origins and finer access rights. Tries all of them
/// and returns the first error.
fn copy_xattrs(from: &Path, to: &Path, prefix: &[u8]) -> io::Result<()> {
    let mut r = Ok(());
    for (name, val) in xattrs(from, prefix)? {
        if let Err(e) = rustix::fs::lsetxattr(to, &*name, &val, rustix::fs::XattrFlags::empty()) {
            r = r.and(Err(e.into()));
        }
    }
    r
}

/// Those of an item whose names begin like this. None if the drive has none.
pub(super) fn xattrs(p: &Path, prefix: &[u8]) -> io::Result<Vec<(OsString, Vec<u8>)>> {
    use rustix::io::Errno;
    let list = |b: &mut Vec<u8>| -> rustix::io::Result<usize> {
        let need = rustix::fs::llistxattr(p, &mut [0u8; 0][..])?;
        // A little more, in case something is added in between.
        b.resize(need + 256, 0);
        rustix::fs::llistxattr(p, &mut b[..])
    };
    let mut names = Vec::new();
    match list(&mut names) {
        Ok(n) => names.truncate(n),
        Err(Errno::NOTSUP | Errno::NOSYS | Errno::PERM | Errno::ACCESS) => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    }
    let mut all = Vec::new();
    for name in names.split(|b| *b == 0).filter(|n| n.starts_with(prefix)) {
        let name = OsStr::from_bytes(name);
        let mut val = vec![0u8; 64 * 1024];
        match rustix::fs::lgetxattr(p, name, &mut val[..]) {
            Ok(n) => {
                val.truncate(n);
                all.push((name.into(), val));
            }
            // Taken away in between.
            Err(Errno::NODATA) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(all)
}

pub(in crate::core) fn is_full(e: &io::Error) -> bool {
    matches!(e.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn how_much_is_written_at_once_follows_the_drive() {
        let mut s = Steady { new: 0, most: 16 << 20 };
        s.took(Duration::from_millis(20));
        assert_eq!(s.most, 32 << 20);
        s.took(Duration::from_millis(300));
        assert_eq!(s.most, 32 << 20);
        (0..9).for_each(|_| s.took(Duration::from_secs(3)));
        assert_eq!(s.most, Steady::LEAST);
        (0..9).for_each(|_| s.took(Duration::ZERO));
        assert_eq!(s.most, Steady::MOST);
    }
}
