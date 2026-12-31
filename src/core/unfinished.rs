//! What must not be forgotten if the app is killed or the power fails.
//!
//! A copy is built under a hidden name. If nothing is left running to remove
//! it, a large one would take up space unseen. And when names change places,
//! one item has to step aside under such a name for a moment. So both are noted
//! on disk while they last, and looked at on the next start.
//!
//! Only what is written down here is ever touched, and only if it is still the
//! same item: that a name looks like one of ours means nothing. The same goes for
//! everything inside an unfinished folder. Another program can have put a file
//! there or written to one of ours, so each is looked at by itself. What Platter
//! did not make, or not like that, is kept, under a name that can be seen.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::hash::{BuildHasher, Hasher};
use std::io::{self, Read, Seek, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use rustix::fs::{AtFlags, Dir, FlockOperation, Mode, OFlags, flock, openat, unlinkat};

use super::aside::name_again;
use super::identity::{Identity, Stamp, arrived, at, exact, itself, parent_fd, rename_this};
use super::places;

const PREFIX: &str = ".platter-";
const SUFFIX: &str = ".part";

/// A drive that has not come back for this long is not waited for any more.
const GIVE_UP: Duration = Duration::from_secs(180 * 86_400);

/// Sixteen letters that nobody can guess.
pub(super) fn random() -> String {
    // Its keys come from the system's source of chance.
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u32(std::process::id());
    format!("{:016x}", h.finish())
}

/// A hidden name beside `dest`. That it is free is only certain once something
/// has been made there that must not exist before.
pub(super) fn temp_name(dest: &Path) -> PathBuf {
    dest.with_file_name(format!("{PREFIX}{}-{}{SUFFIX}", std::process::id(), random()))
}

pub(super) fn is_temp(p: &Path) -> bool {
    let n = p.file_name().map(|n| n.as_bytes()).unwrap_or_default();
    n.starts_with(PREFIX.as_bytes()) && n.ends_with(SUFFIX.as_bytes())
}

fn notes() -> PathBuf {
    places::state_dir().join("platter/unfinished")
}

// ------------------------------------------------------------------- the note

const COPIES: &[u8] = b"copies\0";
const NAMES: &[u8] = b"names\0";
/// What the name of a note begins with until it is locked. Nothing is in it yet.
const NEW: &str = "new";
pub(super) const ASIDE: &[u8] = b"aside\0";

/// A file that says what is going on. It is locked for as long as this app is
/// at it, which is how another start knows to leave it alone.
pub(super) struct Note {
    file: File,
    path: PathBuf,
}

impl Note {
    pub fn new(sort: &str) -> io::Result<Self> {
        fs::create_dir_all(notes())?;
        let name = format!("{sort}-{}-{}", std::process::id(), random());
        // Another Platter that starts just now looks at every note, and takes one
        // that is not locked for a left one. So it is locked before it is called one.
        let (new, path) = (notes().join(format!("{NEW}-{name}")), notes().join(name));
        let file = File::options().write(true).create_new(true).open(&new)?;
        // Not on every server. Then the number of the process has to do.
        let _ = flock(&file, FlockOperation::NonBlockingLockExclusive);
        if let Err(e) = fs::rename(&new, &path) {
            let _ = fs::remove_file(&new);
            return Err(e);
        }
        Ok(Self { file, path })
    }

    pub fn say(&self, what: &[u8]) -> io::Result<()> {
        self.file.write_all_at(what, 0)?;
        self.file.set_len(what.len() as u64)
    }

    pub fn tear_up(self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// How something looked when this app was done with it.
#[derive(Clone, Copy)]
struct Made {
    is: Stamp,
    /// More was about to be written, up to this size. If the app was killed right
    /// then, nobody has noted how it looks since.
    upto: Option<u64>,
}

/// One unfinished item, with everything that was made inside it.
struct Root {
    path: PathBuf,
    id: Identity,
    /// What it is a copy of. Whatever is the same there is no loss.
    from: Option<PathBuf>,
    /// What it was to be called.
    called: OsString,
    /// By their place inside of it. An empty one is the item itself.
    made: HashMap<PathBuf, Made>,
    /// What a program that we have started is to make in it, and how large that
    /// is. It does not tell how it left them.
    theirs: HashMap<PathBuf, u64>,
    /// When that program was started.
    since: i64,
}

/// The unfinished copies of one job.
#[derive(Default)]
pub(super) struct Copies {
    note: Option<Note>,
    list: Vec<Root>,
    /// How long the note is, and what is still to be added to it.
    end: u64,
    more: Vec<u8>,
    /// How long it may get until it is written anew.
    most: u64,
    /// What is about to be made.
    soon: Option<PathBuf>,
}

fn pair(name: &[&[u8]], text: &str) -> Vec<u8> {
    [&name.concat(), &b"\0"[..], text.as_bytes(), b"\0"].concat()
}

impl Root {
    fn record(&self) -> Vec<u8> {
        let mut b = pair(&[self.path.as_os_str().as_bytes()], &self.id.text());
        b.extend(pair(&[b"=", self.called.as_bytes()], "called"));
        if let Some(f) = &self.from {
            b.extend(pair(&[b"<", f.as_os_str().as_bytes()], "from"));
        }
        for (p, n) in &self.theirs {
            b.extend(pair(&[b"?", p.as_os_str().as_bytes()], &format!("{n} {}", self.since)));
        }
        b
    }

    /// All that is known about it.
    fn full_record(&self) -> Vec<u8> {
        let mut b = self.record();
        self.made.iter().for_each(|(p, m)| b.extend(made_record(p, m)));
        b
    }
}

fn made_record(rel: &Path, m: &Made) -> Vec<u8> {
    let more = m.upto.map(|n| format!(" {n}")).unwrap_or_default();
    pair(&[b"./", rel.as_os_str().as_bytes()], &(m.is.text() + &more))
}

/// Says that something is about to be made there.
fn soon_record(p: &Path) -> Vec<u8> {
    pair(&[b"+", p.as_os_str().as_bytes()], "soon")
}

impl Copies {
    /// This is about to be made. Said before, as the app can be killed right
    /// after it was made, and nobody would know whose it is.
    pub fn soon(&mut self, p: &Path) {
        if self.list.is_empty() {
            (self.end, self.more) = (0, COPIES.to_vec());
        }
        self.more.extend(soon_record(p));
        self.soon = Some(p.into());
        self.add(true);
    }

    /// Remove a finished copy that has its name already, because somebody has
    /// stopped a move and the original is whole. `made` is how everything in it
    /// was left, and `from` the original. It is hidden first, and noted down, so
    /// that nobody ever finds half of it. Like with every other unfinished copy,
    /// what is not ours is kept, and this says what it is called then.
    pub fn take_back(
        &mut self,
        dest: &Path,
        id: &Identity,
        from: &Path,
        made: impl Iterator<Item = (PathBuf, Stamp)>,
    ) -> io::Result<Option<PathBuf>> {
        let path = temp_name(dest);
        let from = std::path::absolute(from).ok();
        let made = made.map(|(p, is)| (p, Made { is, upto: None })).collect();
        let called = dest.file_name().unwrap_or_default().into();
        self.list.push(Root { path: path.clone(), id: *id, from, called, made, theirs: HashMap::new(), since: 0 });
        self.compact();
        let now = match rename_this(dest, &path, id) {
            Ok(now) => now,
            Err(e) => {
                self.over(&path);
                return Err(e);
            }
        };
        if let Some(r) = self.list.iter_mut().find(|r| r.path == path) {
            r.id = now.unwrap_or(r.id);
            // For a file, another name counts as a change to it.
            if let (Some(m), Ok(is)) = (r.made.get_mut(Path::new("")), Stamp::at(&path))
                && r.id.same(&is.id)
                && m.is.alike(&is)
            {
                m.is = is;
            }
        }
        self.remove(&path)
    }

    /// This has just been made by us, to be called something else when it is
    /// complete. `from`: what it is a copy of. Failing to write it down must not
    /// stop the copy.
    pub fn begun(&mut self, p: &Path, is: Stamp, called: &OsStr, from: Option<&Path>) {
        let from = from.map(|f| std::path::absolute(f).unwrap_or_else(|_| f.into()));
        let made = HashMap::from([(PathBuf::new(), Made { is, upto: None })]);
        let (theirs, since) = (HashMap::new(), 0);
        let r = Root { path: p.into(), id: is.id, from, called: called.into(), made, theirs, since };
        if self.list.is_empty() {
            // Whatever the note said before is over.
            (self.end, self.more) = (0, COPIES.to_vec());
        }
        self.more.extend(r.record());
        self.list.push(r);
        self.soon = None;
        self.add(true);
    }

    fn change(&mut self, p: &Path, m: Made) -> Option<Vec<u8>> {
        let r = self.list.iter_mut().rev().find(|r| p.starts_with(&r.path))?;
        let rel = p.strip_prefix(&r.path).ok()?;
        let b = made_record(rel, &m);
        r.made.insert(rel.into(), m);
        Some(b)
    }

    /// A program is started now that will make these in there, each up to so
    /// large. Whatever else turns up is not from it.
    pub fn expect(&mut self, p: &Path, all: HashMap<PathBuf, u64>) {
        let Some(r) = self.list.iter_mut().rev().find(|r| r.path == p) else { return };
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        (r.theirs, r.since) = (all, since.map_or(0, |t| t.as_secs() as i64));
        self.compact();
    }

    /// Something of ours looks like this now, inside an unfinished item or the
    /// item itself. `now`: write it down at once. Else it can take a moment, as
    /// for what could also be compared with the original.
    pub fn made(&mut self, p: &Path, is: Stamp, now: bool) {
        if let Some(b) = self.change(p, Made { is, upto: None }) {
            self.more.extend(b);
            self.add(now);
        }
    }

    /// The same, but only for as long as this app is running.
    pub fn sealed(&mut self, p: &Path, is: Stamp) {
        self.change(p, Made { is, upto: None });
    }

    /// This is about to become up to so large.
    pub fn about(&mut self, p: &Path, is: Stamp, upto: u64) {
        if let Some(b) = self.change(p, Made { is, upto: Some(upto) }) {
            self.more.extend(b);
            self.add(true);
        }
    }

    /// What was made under this name, if it was made by us.
    pub fn id(&self, p: &Path) -> Option<Identity> {
        self.list.iter().find(|l| l.path == p).map(|l| l.id)
    }

    /// Is this something that was made here, inside an unfinished item?
    pub fn knows(&self, p: &Path) -> bool {
        let mut of = self.list.iter().rev();
        of.any(|r| p.strip_prefix(&r.path).is_ok_and(|rel| r.made.contains_key(rel)))
    }

    /// It is not to be seen as ours any more, as it has another name now.
    pub fn forget(&mut self, p: &Path) {
        if let Some(r) = self.list.iter_mut().rev().find(|r| p.starts_with(&r.path))
            && let Ok(rel) = p.strip_prefix(&r.path)
        {
            r.made.remove(rel);
        }
    }

    /// Which files and links in an unfinished folder do not look the way we left
    /// them any more, or are gone.
    pub fn changed(&self, p: &Path) -> Vec<PathBuf> {
        let Some(r) = self.list.iter().find(|r| r.path == p) else { return Vec::new() };
        let renewed = r.renewed();
        let as_left = |rel: &Path, m: &Made| {
            let last = renewed.get(&m.is.id.anywhere()).filter(|l| l.alike(&m.is)).unwrap_or(&m.is);
            Stamp::at(&p.join(rel)).is_ok_and(|now| last.untouched(&now))
        };
        let files = r.made.iter().filter(|(_, m)| !m.is.id.is_dir());
        let mut all: Vec<_> = files.filter(|(rel, m)| !as_left(rel, m)).map(|(rel, _)| rel.clone()).collect();
        all.sort();
        all
    }

    /// It has got its real name, or is gone.
    pub fn over(&mut self, p: &Path) {
        self.list.retain(|l| l.path != p);
        // The next one writes over it. Whatever is not there is not looked for.
    }

    fn add(&mut self, now: bool) {
        if self.more.is_empty() || !now && self.more.len() < 32 << 10 {
            return;
        }
        if self.note.is_none() {
            self.note = Note::new("copies").ok();
        }
        if let Some(n) = &self.note {
            let r = if self.end == 0 { n.say(&self.more) } else { n.file.write_all_at(&self.more, self.end) };
            if r.is_ok() {
                self.end += self.more.len() as u64;
            }
        }
        self.more.clear();
        if self.end > self.most.max(1 << 20) {
            self.compact();
        }
    }

    /// Write only what counts now, as every change to a file adds a line.
    fn compact(&mut self) {
        let mut b = COPIES.to_vec();
        self.list.iter().for_each(|r| b.extend(r.full_record()));
        b.extend(self.soon.iter().flat_map(|p| soon_record(p)));
        if self.note.is_none() {
            self.note = Note::new("copies").ok();
        }
        if let Some(n) = &self.note
            && n.say(&b).is_ok()
        {
            self.end = b.len() as u64;
        }
        self.more.clear();
        self.most = 4 * b.len() as u64;
    }

    /// Remove something of ours. If it cannot be done now, as when the drive was
    /// pulled out, the next start tries again.
    ///
    /// Something else can be in it that is not ours. That is kept: this says
    /// what it is called then.
    pub fn remove(&mut self, p: &Path) -> io::Result<Option<PathBuf>> {
        let Some(r) = self.list.iter().find(|l| l.path == p) else { return Ok(None) };
        let left = match r.clear(None) {
            Ok(true) => None,
            Ok(false) => Some(r.show()?),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        self.over(p);
        Ok(left)
    }

    /// Remove one thing inside an unfinished item, if it is as we left it.
    pub fn discard(&mut self, p: &Path) -> io::Result<bool> {
        let Some(r) = self.list.iter_mut().rev().find(|r| p.starts_with(&r.path)) else { return Ok(false) };
        let rel = p.strip_prefix(&r.path).unwrap_or(p).to_path_buf();
        let (dir, name) = parent_fd(p)?;
        let mut renewed = r.renewed();
        let gone = r.clear_one(&dir, name, &rel, None, &mut renewed)?;
        if gone {
            let was = r.made.remove(&rel);
            // Its other names look different now, and are still ours.
            if let Some(now) = was.and_then(|w| renewed.get(&w.is.id.anywhere()).copied()) {
                for m in r.made.values_mut().filter(|m| m.is.id == now.id && now.touched > m.is.touched) {
                    m.is = now;
                }
            }
        }
        Ok(gone)
    }
}

/// Said about what is kept of an unfinished item.
pub(super) const NOT_OURS: &str = "Another program had put something into the unfinished copy, or changed it. So that nothing is lost, that was kept here";

impl Drop for Copies {
    fn drop(&mut self) {
        let Some(n) = self.note.take() else { return };
        if self.list.is_empty() {
            return n.tear_up();
        }
        let mut b = COPIES.to_vec();
        self.list.iter().for_each(|r| b.extend(r.full_record()));
        let _ = n.say(&b);
    }
}

/// Far deeper than anything made on purpose.
const DEEPEST: usize = 20_000;

/// How files with several names look by now. Giving one another name or taking
/// one away changes it under all of them. Without the number of the drive, which
/// can be another one after a restart.
type Renewed = HashMap<Identity, Stamp>;

impl Root {
    /// Remove all of it that is certain to be ours. `true` if nothing is left.
    /// `noted`: when the note was written last, if that was in an earlier run.
    fn clear(&self, noted: Option<i64>) -> io::Result<bool> {
        let now = Stamp::at(&self.path)?;
        if !self.id.left_at(&self.path)? {
            log::warn!("an unfinished copy was left alone: something else is there now");
            return Err(io::ErrorKind::NotFound.into());
        }
        let (above, name) = parent_fd(&self.path)?;
        let mut renewed = self.renewed();
        if !now.id.is_dir() {
            return self.clear_one(&above, name, Path::new(""), noted, &mut renewed);
        }
        let dir = self.open_dir(&above, name, &now.id, true)?;
        Ok(self.walk(&dir, Path::new(""), noted, &mut renewed, 0)? && self.rmdir(&above, name)?)
    }

    /// The last that is known of each file, whichever of its names it was noted
    /// down with.
    fn renewed(&self) -> Renewed {
        let mut all = Renewed::new();
        for m in self.made.values().filter(|m| !m.is.id.is_dir()) {
            let last = all.entry(m.is.id.anywhere()).or_insert(m.is);
            if m.is.touched > last.touched {
                *last = m.is;
            }
        }
        all
    }

    fn rmdir(&self, above: &OwnedFd, name: &OsStr) -> io::Result<bool> {
        match unlinkat(above, name, AtFlags::REMOVEDIR) {
            Ok(()) => Ok(true),
            Err(rustix::io::Errno::NOTEMPTY | rustix::io::Errno::EXIST) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    fn open_dir(&self, above: &OwnedFd, name: &OsStr, id: &Identity, ours: bool) -> io::Result<OwnedFd> {
        let how = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        // It may have the rights of the original already, which can keep us out.
        if ours {
            let look = openat(above, name, OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())?;
            let mode = rustix::fs::fstat(&look)?.st_mode;
            if Identity::of_open(look.as_fd())?.same(id) && mode & 0o700 != 0o700 {
                let open = Mode::from_raw_mode(mode & 0o7777 | 0o700);
                let _ = rustix::fs::chmod(itself(&look), open);
            }
        }
        let dir = openat(above, name, how, Mode::empty())?;
        if Identity::of_open(dir.as_fd())?.same(id) { Ok(dir) } else { Err(super::identity::changed()) }
    }

    fn walk(
        &self,
        dir: &OwnedFd,
        rel: &Path,
        noted: Option<i64>,
        renewed: &mut Renewed,
        depth: usize,
    ) -> io::Result<bool> {
        if depth > DEEPEST {
            return Ok(false);
        }
        let mut names = Vec::new();
        for e in Dir::read_from(dir)? {
            let e = e?;
            if !matches!(e.file_name().to_bytes(), b"." | b"..") {
                names.push(OsStr::from_bytes(e.file_name().to_bytes()).to_os_string());
            }
        }
        let mut all = true;
        for n in names {
            let (p, here) = (at(dir, &n), rel.join(&n));
            let now = match Stamp::at(&p) {
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                r => r?,
            };
            if !now.id.is_dir() {
                all &= self.clear_one(dir, &n, &here, noted, renewed)?;
                continue;
            }
            let ours = self.made.get(&here).is_some_and(|m| m.is.id.left_at(&p).unwrap_or(false));
            // Made by us, but the note got lost: then what is in it can still be
            // compared with the original.
            let like =
                || self.from.as_ref().is_some_and(|f| fs::symlink_metadata(f.join(&here)).is_ok_and(|m| m.is_dir()));
            if !ours && !like() && !self.theirs.contains_key(&here) {
                all = false;
                continue;
            }
            let sub = self.open_dir(dir, &n, &now.id, ours)?;
            all &= self.walk(&sub, &here, noted, renewed, depth + 1)? && self.rmdir(dir, &n)?;
        }
        Ok(all)
    }

    /// Remove a file or a link, if it is ours and nobody has changed it.
    fn clear_one(
        &self,
        dir: &OwnedFd,
        name: &OsStr,
        rel: &Path,
        noted: Option<i64>,
        renewed: &mut Renewed,
    ) -> io::Result<bool> {
        let p = at(dir, name);
        let look = File::from(openat(dir, name, OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())?);
        let m = look.metadata()?;
        let now = Stamp::of(&m);
        if !self.is_ours(&p, rel, &now, noted, renewed) {
            return Ok(false);
        }
        // Nobody else can know such a name. With another one of these it would be
        // in no note, and stay for ever if the app was killed right then.
        if is_temp(Path::new(name)) {
            if !now.id.same(&Identity::of(&fs::symlink_metadata(&p)?)) || !now.alike(&Stamp::at(&p)?) {
                return Ok(false);
            }
            unlinkat(dir, name, AtFlags::empty())?;
            if m.nlink() > 1
                && let Ok(m) = look.metadata()
            {
                renewed.insert(now.id.anywhere(), Stamp::of(&m));
            }
            return Ok(true);
        }
        // Out of the way first, or somebody could change places with it now.
        let hidden = temp_name(Path::new(name)).into_os_string();
        match super::aside::hide(dir, name, &hidden) {
            Ok(()) => {
                let h = at(dir, &hidden);
                if arrived(&h, &now.id).is_none() || !now.alike(&Stamp::at(&h)?) {
                    name_again(dir, &hidden, name, Identity::at(&h)?.is_dir())?;
                    return Ok(false);
                }
                unlinkat(dir, &*hidden, AtFlags::empty())?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true),
            // A drive that cannot even give another name any more. Nobody else
            // has a reason to be at this place.
            Err(_) => unlinkat(dir, name, AtFlags::empty())?,
        }
        if m.nlink() > 1
            && let Ok(m) = look.metadata()
        {
            renewed.insert(now.id.anywhere(), Stamp::of(&m));
        }
        Ok(true)
    }

    fn is_ours(&self, p: &Path, rel: &Path, now: &Stamp, noted: Option<i64>, renewed: &Renewed) -> bool {
        // Put aside to be removed, and then the app was killed.
        let aside = || {
            let mut of = self.made.values();
            of.find(|m| is_temp(rel) && m.is.id.left_at(p).unwrap_or(false) && m.is.alike(now)).is_some()
        };
        if let Some(m) = self.made.get(rel) {
            let is = renewed.get(&now.id.anywhere()).filter(|r| r.alike(&m.is)).unwrap_or(&m.is);
            if is.left_at(p).unwrap_or(false) {
                return true;
            }
            // Killed between writing to it and writing that down.
            if let (Some(upto), Some(noted)) = (m.upto, noted)
                && m.is.id.left_at(p).unwrap_or(false)
                && (m.is.len..=upto).contains(&now.len)
                && now.written_after(noted) <= 1
            {
                return true;
            }
        } else if aside() {
            return true;
        } else if self.theirs.get(rel).is_some_and(|most| now.len <= *most) && now.written_after(self.since) < 0 {
            // The program gave it the date that it has in the archive. Whatever
            // was done to it since would have changed that.
            return true;
        }
        self.from.as_ref().is_some_and(|f| {
            let whole = if rel.as_os_str().is_empty() { f.clone() } else { f.join(rel) };
            nothing_new(p, &whole).unwrap_or(false)
        })
    }

    /// Something in it is not ours. Give it a name that can be seen.
    fn show(&self) -> io::Result<PathBuf> {
        let id = Identity::at(&self.path)?;
        let called = self.path.with_file_name(&self.called);
        let mut r = Err(io::ErrorKind::AlreadyExists.into());
        for _ in 0..100 {
            let to = super::ops::marked(&called, " (left over)", id.is_dir());
            r = rename_this(&self.path, &to, &id).map(|_| to);
            if !r.as_ref().is_err_and(|e| e.kind() == io::ErrorKind::AlreadyExists) {
                break;
            }
        }
        r
    }
}

/// Is everything in an unfinished copy also in the original, at the same place?
/// Then nothing is lost with it. What has not been written yet reads as zeros.
fn nothing_new(part: &Path, whole: &Path) -> io::Result<bool> {
    if fs::symlink_metadata(part)?.is_symlink() {
        return Ok(fs::read_link(part)? == fs::read_link(whole)?);
    }
    let open = |p: &Path| File::options().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(p);
    let (a, b) = (open(part)?, open(whole)?);
    if !a.metadata()?.is_file() || !b.metadata()?.is_file() {
        return Ok(false);
    }
    let read = |f: &File, buf: &mut [u8], from: u64| -> io::Result<usize> {
        let mut n = 0;
        while n < buf.len() {
            match f.read_at(&mut buf[n..], from + n as u64) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(n)
    };
    let (mut x, mut y) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    let mut at = 0;
    loop {
        let n = read(&a, &mut x, at)?;
        if n == 0 {
            return Ok(true);
        }
        let k = read(&b, &mut y, at)?;
        y[k..].fill(0);
        if x[..n] != y[..n] {
            let pages = x[..n].chunks(4096).zip(y[..n].chunks(4096));
            if pages.into_iter().any(|(x, y)| x != y && x.iter().any(|b| *b != 0)) {
                return Ok(false);
            }
        }
        at += n as u64;
    }
}

// ------------------------------------------------------ names that change places

/// One item gets another name.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Step {
    pub from: PathBuf,
    pub to: PathBuf,
    pub id: Identity,
}

/// Several steps of which either all are done or none.
pub(super) struct Names(Note);

impl Names {
    /// Write down what is about to happen, and make sure it is on the disk.
    pub fn begin(steps: &[Step]) -> io::Result<Self> {
        let n = Note::new("names")?;
        let mut b = NAMES.to_vec();
        for s in steps {
            let (from, to) = (s.from.as_os_str().as_bytes(), s.to.as_os_str().as_bytes());
            b.extend([from, b"\0", to, b"\0", s.id.text().as_bytes(), b"\0"].concat());
        }
        let done = n.say(&b).and_then(|()| n.file.sync_all()).and_then(|()| File::open(notes())?.sync_all());
        match done {
            Ok(()) => Ok(Self(n)),
            Err(e) => {
                n.tear_up();
                Err(e)
            }
        }
    }

    /// Nothing of it is left half done.
    pub fn over(self) {
        self.0.tear_up();
    }
}

/// Step `i` was made, and `now` is there. On some drives that is a copy, which
/// counts as the same item from here on.
pub(super) fn copied(steps: &mut [Step], i: usize, now: Option<Identity>) {
    let was = steps[i].id;
    if let Some(now) = now.filter(|n| *n != was) {
        steps.iter_mut().filter(|s| s.id == was).for_each(|s| s.id = now);
    }
}

/// Go back, the last step first. Says which items are not where they were.
pub(super) fn take_back(steps: &mut [Step]) -> Vec<(Step, io::Error)> {
    let mut stuck: Vec<(Step, io::Error)> = Vec::new();
    for i in (0..steps.len()).rev() {
        let s = &steps[i];
        // Not there: this step was never made, or has been taken back.
        if !s.id.still_at(&s.to).unwrap_or(false) {
            continue;
        }
        match rename_this(&s.to, &s.from, &s.id) {
            Ok(now) => copied(steps, i, now),
            Err(e) => stuck.push((s.clone(), e)),
        }
    }
    stuck
}

// ------------------------------------------------------------- the next start

/// What was found and put right.
#[derive(Default, Debug)]
pub struct Tidied {
    /// Unfinished copies that were removed.
    pub removed: usize,
    /// What was in unfinished copies and is not from this app, or was changed by
    /// others. It was kept, and can be found here.
    pub kept: Vec<PathBuf>,
    /// Items that have their old names again after a rename was cut short, or
    /// deleting or moving them.
    pub renamed: Vec<PathBuf>,
    /// The same, but the old name was taken: what it was, and what it is now.
    pub renamed_else: Vec<(PathBuf, PathBuf)>,
}

/// Removes what earlier runs left behind and returns how many items that was.
pub fn clean() -> usize {
    tidy().removed
}

/// Put right what earlier runs could not finish.
pub fn tidy() -> Tidied {
    let mut done = Tidied::default();
    let mut all: Vec<PathBuf> = fs::read_dir(notes()).into_iter().flatten().flatten().map(|e| e.path()).collect();
    // What only stepped aside comes first: it has the first claim to its name.
    all.sort_by_key(|p| !p.file_name().is_some_and(|n| n.as_bytes().starts_with(b"aside-")));
    for path in all {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut parts = name.split('-');
        let sort = parts.next().unwrap_or_default();
        if sort == NEW {
            // Never locked here, as somebody may be about to. A day is long enough.
            let day = |t: std::time::SystemTime| t.elapsed().is_ok_and(|t| t > Duration::from_secs(86_400));
            if fs::metadata(&path).and_then(|m| m.modified()).is_ok_and(day) {
                let _ = fs::remove_file(&path);
            }
            continue;
        }
        if !matches!(sort, "copies" | "names" | "aside") {
            // Of a version that only wrote down the folder. What in it was ours
            // cannot be told from what only looks like it, so all of it stays.
            if sort.parse::<u32>().is_ok_and(|pid| !running(pid)) {
                log::info!("an old note about unfinished copies was dropped");
                let _ = fs::remove_file(&path);
            }
            continue;
        }
        let Ok(mut file) = File::open(&path) else { continue };
        match flock(&file, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => {}
            Err(rustix::io::Errno::WOULDBLOCK) => continue, // Still at it.
            Err(_) => {
                if parts.next().and_then(|p| p.parse().ok()).is_none_or(running) {
                    continue;
                }
            }
        }
        let mut b = Vec::new();
        if file.read_to_end(&mut b).is_err() {
            continue;
        }
        let over = if let Some(b) = b.strip_prefix(COPIES) {
            let noted = file.metadata().map_or(0, |m| m.mtime());
            remove_copies(b, noted, &mut done)
        } else if let Some(b) = b.strip_prefix(ASIDE) {
            end_aside(b, &mut done)
        } else if let Some(b) = b.strip_prefix(NAMES) {
            finish_names(b, &mut done)
        } else {
            true // Never got as far as saying anything.
        };
        // What is on a drive that is not plugged in is looked for next time.
        let old = || file.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|t| t > GIVE_UP));
        if over || old() {
            let _ = fs::remove_file(&path);
        }
    }
    done
}

fn fields(b: &[u8]) -> Vec<&[u8]> {
    let mut v: Vec<&[u8]> = b.split(|b| *b == 0).collect();
    // What comes after the last mark was not written completely.
    v.pop();
    v
}

fn path(b: &[u8]) -> PathBuf {
    PathBuf::from(OsString::from_vec(b.to_vec()))
}

fn identity(b: &[u8]) -> Option<Identity> {
    Identity::from_text(std::str::from_utf8(b).ok()?)
}

/// Is the folder it should be in out of reach?
fn away(p: &Path) -> bool {
    !p.parent().is_some_and(Path::is_dir)
}

/// Read what [`Copies`] has written.
fn read_copies(b: &[u8]) -> Vec<Root> {
    let mut all: Vec<Root> = Vec::new();
    // What is said about things inside belongs to the last item before it.
    let mut in_one = false;
    for f in fields(b).as_chunks::<2>().0 {
        let text = std::str::from_utf8(f[1]).unwrap_or_default();
        match (f[0].first(), all.last_mut().filter(|_| in_one)) {
            (Some(b'/'), _) => {
                let (p, id) = (path(f[0]), Identity::from_text(text));
                in_one = is_temp(&p) && id.is_some();
                if let Some(id) = id.filter(|_| in_one) {
                    let (made, theirs) = (HashMap::new(), HashMap::new());
                    let called = "Unfinished copy".into();
                    all.push(Root { path: p, id, from: None, called, made, theirs, since: 0 });
                }
            }
            (Some(b'='), Some(r)) if f[0].len() > 1 && !f[0].contains(&b'/') => r.called = path(&f[0][1..]).into(),
            (Some(b'<'), Some(r)) => r.from = Some(path(&f[0][1..])).filter(|p| p.is_absolute()),
            (Some(b'?'), Some(r)) => {
                let two = text.split_once(' ').and_then(|(n, t)| Some((n.parse().ok()?, t.parse().ok()?)));
                if let Some((n, since)) = two {
                    r.theirs.insert(path(&f[0][1..]), n);
                    r.since = since;
                }
            }
            (Some(b'.'), Some(r)) => {
                if let (Some((is, upto)), Some(rel)) = (Stamp::from_text(text), f[0].strip_prefix(b"./")) {
                    r.made.insert(path(rel), Made { is, upto: upto.and_then(|n| n.parse().ok()) });
                }
            }
            _ => {}
        }
    }
    all
}

/// Remove something that was made and not noted down any more. Nobody else can
/// know its name, and only what has nothing in it goes. `false`: it has.
fn remove_new(p: &Path) -> io::Result<bool> {
    let m = fs::symlink_metadata(p)?;
    if m.is_dir() {
        return match fs::remove_dir(p) {
            Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(false),
            r => r.map(|()| true),
        };
    }
    if !(m.is_symlink() || m.is_file() && m.len() == 0) {
        return Ok(false);
    }
    fs::remove_file(p).map(|()| true)
}

/// `true` if nothing is left to do.
fn remove_copies(b: &[u8], noted: i64, done: &mut Tidied) -> bool {
    let mut over = true;
    let all = read_copies(b);
    for f in fields(b).as_chunks::<2>().0 {
        let Some(p) = f[0].strip_prefix(b"+").map(path) else { continue };
        // If it was noted down after that as well, more is known about it.
        if !p.is_absolute() || !is_temp(&p) || all.iter().any(|r| r.path == p) {
            continue;
        }
        match remove_new(&p) {
            Ok(true) => done.removed += 1,
            Ok(false) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => over &= !away(&p),
            Err(_) => over = false,
        }
    }
    for r in all {
        match r.clear(Some(noted)) {
            Ok(true) => done.removed += 1,
            Ok(false) => match r.show() {
                Ok(p) => done.kept.push(p),
                Err(_) => over = false,
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => over &= !away(&r.path),
            Err(_) => over = false,
        }
    }
    over
}

/// Give what had stepped aside its name back. `true` if nothing is left to do.
fn end_aside(b: &[u8], done: &mut Tidied) -> bool {
    let mut over = true;
    for f in fields(b).as_chunks::<3>().0 {
        let (from, hidden, Some(_)) = (path(f[0]), path(f[1]), identity(f[2])) else { continue };
        if !from.is_absolute() || !is_temp(&hidden) || from.parent() != hidden.parent() {
            continue;
        }
        // Nobody else can know such a name. So whatever has it was put there by
        // us, also if it was the wrong item and had to go back.
        let Ok(id) = Identity::at(&hidden) else {
            over &= !away(&hidden);
            continue;
        };
        let mut to = from.clone();
        let r = (0..100).find_map(|_| match rename_this(&hidden, &to, &id) {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                to = super::ops::free_name(&from);
                None
            }
            r => Some(r),
        });
        match r {
            Some(Ok(_)) if to == from => done.renamed.push(from),
            Some(Ok(_)) => done.renamed_else.push((from, to)),
            _ => over = false,
        }
    }
    over
}

/// `true` if nothing is left to do.
fn finish_names(b: &[u8], done: &mut Tidied) -> bool {
    let mut steps = Vec::new();
    for f in fields(b).as_chunks::<3>().0 {
        let (from, to, Some(id)) = (path(f[0]), path(f[1]), identity(f[2])) else { return true };
        if !from.is_absolute() || !to.is_absolute() {
            return true;
        }
        steps.push(Step { from, to, id });
    }
    if steps.iter().any(|s| away(&s.from) || away(&s.to)) {
        return false;
    }
    // By now, the drive may have another number.
    for s in &mut steps {
        for p in [&s.from, &s.to] {
            if s.id.left_at(p).unwrap_or(false)
                && let Ok(now) = Identity::at(p)
            {
                s.id = now;
            }
        }
    }
    // Where names can only change by copying, it is another item now. Nobody
    // else can know this name, and giving it back the old one harms nobody.
    for i in 0..steps.len() {
        let s = &steps[i];
        if is_temp(&s.to)
            && !s.id.still_at(&s.from).unwrap_or(false)
            && let Ok(now) = Identity::at(&s.to)
        {
            copied(&mut steps, i, Some(now));
        }
    }
    // Everybody has arrived. Only the note was not torn up any more.
    if steps.iter().all(|s| is_temp(&s.to) || s.id.still_at(&s.to).unwrap_or(false)) {
        return true;
    }
    let before: Vec<bool> = steps.iter().map(|s| s.id.still_at(&s.from).unwrap_or(false)).collect();
    take_back(&mut steps);
    let mut over = true;
    for (s, was_there) in steps.iter().zip(before) {
        if is_temp(&s.from) {
            continue;
        }
        if s.id.still_at(&s.from).unwrap_or(false) {
            if !was_there {
                done.renamed.push(s.from.clone());
            }
        } else if is_temp(&s.to) && s.id.still_at(&s.to).unwrap_or(false) {
            // Its name is taken, but it must not stay hidden.
            let at = super::ops::free_name(&s.from);
            match rename_this(&s.to, &at, &s.id) {
                Ok(_) => done.renamed_else.push((s.from.clone(), at)),
                Err(_) => over = false,
            }
        }
    }
    over
}

/// Process numbers are used again, so also check that it is this program.
fn running(pid: u32) -> bool {
    let comm = |p: &str| fs::read(format!("/proc/{p}/comm")).ok();
    comm(&pid.to_string()).is_some_and(|c| Some(c) == comm("self"))
}

/// A file of ours that is being written. It notices if somebody else writes to
/// it as well, where a drive says enough for that.
pub(super) struct Own {
    file: File,
    path: PathBuf,
    copies: Rc<RefCell<Copies>>,
    last: Stamp,
    exact: bool,
}

/// Said when something unfinished was changed by others.
pub(super) fn spoiled() -> io::Error {
    io::Error::other("Another program changed it before it was finished")
}

impl Own {
    /// A new file inside an unfinished folder.
    pub fn inside(copies: &Rc<RefCell<Copies>>, path: &Path, mode: u32) -> io::Result<Self> {
        let file = File::options().write(true).create_new(true).mode(mode).open(path)?;
        let last = Stamp::of(&file.metadata()?);
        copies.borrow_mut().made(path, last, true);
        Ok(Self { file, path: path.into(), copies: copies.clone(), last, exact: exact(path) })
    }

    /// Nothing more is written to it. `f`: its date and the like.
    pub fn end(self, f: impl FnOnce(&File)) -> io::Result<()> {
        if !self.untouched()? {
            return Err(spoiled());
        }
        f(&self.file);
        self.copies.borrow_mut().made(&self.path, Stamp::of(&self.file.metadata()?), true);
        Ok(())
    }

    pub fn metadata(&self) -> io::Result<fs::Metadata> {
        self.file.metadata()
    }
    pub fn sync_all(&self) -> io::Result<()> {
        self.file.sync_all()
    }
    /// Is it still as it was left here?
    pub fn untouched(&self) -> io::Result<bool> {
        Ok(!self.exact || self.last.untouched(&Stamp::of(&self.file.metadata()?)))
    }
}

impl Write for Own {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if !self.untouched()? {
            return Err(spoiled());
        }
        let upto = self.last.len.max(self.file.stream_position()? + b.len() as u64);
        self.copies.borrow_mut().about(&self.path, self.last, upto);
        let r = self.file.write(b);
        self.last = Stamp::of(&self.file.metadata()?);
        self.copies.borrow_mut().made(&self.path, self.last, true);
        r
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}
impl Read for Own {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.file.read(b)
    }
}
impl Seek for Own {
    fn seek(&mut self, to: io::SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

/// A file of ours that is removed again unless it is given its real name.
pub(super) struct TempFile {
    pub path: PathBuf,
    pub id: Identity,
    copies: Rc<RefCell<Copies>>,
}

impl TempFile {
    /// Make one beside `dest`. Never touches anything that is there already.
    pub fn new(dest: &Path) -> io::Result<(Own, Self)> {
        let path = temp_name(dest);
        let copies = Rc::new(RefCell::new(Copies::default()));
        copies.borrow_mut().soon(&path);
        let file = File::options().read(true).write(true).create_new(true).open(&path)?;
        let last = Stamp::of(&file.metadata()?);
        copies.borrow_mut().begun(&path, last, dest.file_name().unwrap_or_default(), None);
        let own = Own { file, path: path.clone(), copies: copies.clone(), last, exact: exact(&path) };
        Ok((own, Self { path, id: last.id, copies }))
    }

    /// It has its real name now.
    pub fn done(self) {
        self.copies.borrow_mut().over(&self.path);
    }

    /// Remove it. If others have changed it, it is kept, and this says where.
    pub fn remove(self) -> io::Result<Option<PathBuf>> {
        self.copies.borrow_mut().remove(&self.path)
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = self.copies.borrow_mut().remove(&self.path);
    }
}

/// Write everything into a new file of ours. Whatever goes wrong, only that
/// one is removed. `mode`: the most that others may do with it, from the first
/// moment on.
pub(super) fn new_file(path: &Path, mode: u32, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<Identity> {
    let mut f = File::options().write(true).create_new(true).mode(mode).open(path)?;
    let id = Identity::of(&f.metadata()?);
    match fill(&mut f).and_then(|()| f.flush()) {
        Ok(()) => Ok(id),
        Err(e) => {
            if id.still_at(path).unwrap_or(false) {
                let _ = fs::remove_file(path);
            }
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_there_only_as_long_as_it_says_something() {
        let d = tempfile::tempdir().unwrap();
        let ours = |c: &Copies| c.note.as_ref().map(|n| n.path.clone());
        // Finished, removed, or left behind.
        let new = |n: &str| {
            let p = d.path().join(n);
            fs::write(&p, "x").unwrap();
            let mut c = Copies::default();
            c.begun(&p, Stamp::at(&p).unwrap(), OsStr::new(n), None);
            let note = ours(&c).unwrap();
            assert!(note.exists());
            (c, p, note)
        };
        let (mut c, p, note) = new("a");
        c.over(&p);
        drop(c);
        assert!(!note.exists() && p.exists());
        let (mut c, p, note) = new("b");
        c.remove(&p).unwrap();
        drop(c);
        assert!(!note.exists() && !p.exists());
        let (c, p, note) = new("c");
        drop(c);
        assert!(note.exists() && p.exists(), "still to be removed, so the next start has to know");
    }

    /// Another window that opens right now must not take it for one of a crash.
    #[test]
    fn what_was_just_made_goes_only_if_nothing_is_in_it() {
        let d = tempfile::tempdir().unwrap();
        let new = || temp_name(&d.path().join("x"));
        let (empty, full, folder, busy, link, other) = (new(), new(), new(), new(), new(), d.path().join("plain"));
        fs::write(&empty, "").unwrap();
        fs::write(&full, "x").unwrap();
        fs::write(&other, "").unwrap();
        fs::create_dir(&folder).unwrap();
        fs::create_dir(&busy).unwrap();
        fs::write(busy.join("a"), "").unwrap();
        std::os::unix::fs::symlink("nowhere", &link).unwrap();
        let all = [&empty, &full, &folder, &busy, &link, &other];
        let note: Vec<u8> = all.iter().flat_map(|p| soon_record(p)).collect();
        assert!(remove_copies(&note, 0, &mut Tidied::default()));
        let left = all.map(|p| fs::symlink_metadata(p).is_ok());
        assert_eq!(left, [false, true, false, true, false, true]);
    }

    #[test]
    fn a_note_is_locked_before_it_can_be_found() {
        fs::create_dir_all(notes()).unwrap();
        let over = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            let t = s.spawn(|| {
                let (mut free, mut seen) = (0, 0);
                while !over.load(std::sync::atomic::Ordering::Relaxed) {
                    for e in fs::read_dir(notes()).unwrap().flatten() {
                        if !e.file_name().as_bytes().starts_with(b"test-") {
                            continue;
                        }
                        let Ok(f) = File::open(e.path()) else { continue };
                        seen += 1;
                        let got = flock(&f, FlockOperation::NonBlockingLockExclusive).is_ok();
                        // One that has been torn up is of no interest any more.
                        free += u32::from(got && f.metadata().unwrap().nlink() > 0);
                    }
                }
                (free, seen)
            });
            for _ in 0..5000 {
                let n = Note::new("test").unwrap();
                n.say(b"something").unwrap();
                n.tear_up();
            }
            over.store(true, std::sync::atomic::Ordering::Relaxed);
            let (free, seen) = t.join().unwrap();
            assert!(seen > 0, "nobody has looked");
            assert_eq!(free, 0, "of {seen} notes, so many could be taken for old ones");
        });
    }
}
