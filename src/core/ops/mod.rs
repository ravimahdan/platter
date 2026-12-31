//! Copying, moving, deleting and packing.
//!
//! The rules that keep files safe:
//! * Nothing is ever overwritten. "Replace" moves the old item to the Trash.
//! * A path is not an item. What was decided about, copied or made is known by
//!   more than its name, and looked at again before it is removed or replaced.
//! * A copy is built under a temporary name and renamed when it is complete,
//!   so a half-written file never appears under the real name.
//! * A move to another drive removes exactly those originals that were copied,
//!   only after the drive has confirmed the copies, and only if neither they
//!   nor the copies have changed since.
//! * Folders of the system, the home folder and folders with a drive mounted
//!   inside them are never moved or deleted as a whole.

mod copy;
mod erase;
mod guard;
mod names;
mod originals;
mod progress;
mod transfer;

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use super::archive::{pack, unpack};
use super::identity::{Identity, Seen, changed, rename_this};
use super::perms;
use super::reach::Folder;
use super::trash::{self, Trashed};
use super::unfinished::Step;

pub(super) use copy::{each_file, is_full};
pub use guard::protected;
pub use names::{create, create_free, free_name, odd_name, rename, rename_many, rename_new, valid_name};
pub(super) use names::{folder_without_flag, marked, publish, rename_or_copy};
pub use progress::{Answers, Choice, Clash, ClashSort, Kind, Phase, Progress, Question, Reply, Side};
pub(super) use transfer::{can_write, has_room, transfer};

/// What to do when a name is already taken.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Conflict {
    Ask,
    KeepBoth,
    Replace,
    Skip,
    /// Folders are put together; everything else keeps both.
    Merge,
}

/// An item and what is wrong with it.
pub type Failure = (PathBuf, String);

/// Something to do with files.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Copy {
        items: Vec<PathBuf>,
        to: PathBuf,
        conflict: Conflict,
    },
    Move {
        items: Vec<PathBuf>,
        to: PathBuf,
        conflict: Conflict,
    },
    /// Each item into the folder it is paired with.
    Transfer {
        pairs: Vec<(PathBuf, PathBuf)>,
        moving: bool,
        conflict: Conflict,
    },
    /// Links that point to the items.
    Link {
        items: Vec<PathBuf>,
        to: PathBuf,
    },
    Trash(Vec<PathBuf>),
    Delete(Vec<PathBuf>),
    /// Exactly these, as they were when somebody agreed to it.
    DeleteThese(Vec<Seen>),
    /// The same, and only out of a Trash: the one at home, or of these drives.
    EmptyTrash {
        items: Vec<Seen>,
        drives: Vec<PathBuf>,
    },
    /// Items inside a Trash `files` folder.
    Restore {
        items: Vec<PathBuf>,
        conflict: Conflict,
    },
    /// Give everything in a folder the rights this folder has.
    Access {
        root: PathBuf,
    },
    Rename(Vec<(PathBuf, String)>),
    /// Unpack archives into a folder, or each into a new one there.
    Unpack {
        items: Vec<PathBuf>,
        to: PathBuf,
        own_folder: bool,
    },
    /// Take some files and folders out of one archive, by the names its list has.
    TakeOut {
        archive: PathBuf,
        names: Vec<String>,
        to: PathBuf,
    },
    /// Make an archive.
    Pack(pack::Making),
    Undo(Undo),
    /// One of the others, but only for the items that were there when somebody
    /// asked for it. Between that and its turn, another one can take a place.
    Exactly(Box<Op>, Meant),
}

/// Which items some paths stood for.
pub type Meant = HashMap<PathBuf, Identity>;

/// What to do to take a finished operation back.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Undo {
    pub label: String,
    /// `(from, to)`: moved from the first to the second.
    pub moved: Vec<(PathBuf, PathBuf)>,
    pub created: Vec<PathBuf>,
    pub trashed: Vec<Trashed>,
    /// The rights things had before.
    pub modes: Vec<(PathBuf, u32)>,
    /// Folders that went when their contents had gone into another one.
    /// Innermost first.
    pub(super) emptied: Vec<Emptied>,
    /// Which items those paths stood for. Without this, nothing is done to them.
    pub(super) items: HashMap<PathBuf, Identity>,
    /// Where the folders that things came from really are.
    pub(super) places: HashMap<PathBuf, PathBuf>,
}

/// A folder that is not there any more, to make it again.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Emptied {
    pub path: PathBuf,
    /// Its path without links.
    real: PathBuf,
    mode: u32,
    modified: std::time::SystemTime,
    extras: Vec<(OsString, Vec<u8>)>,
}

impl Emptied {
    fn of(p: &Path) -> io::Result<Self> {
        let m = fs::symlink_metadata(p)?;
        Ok(Self {
            path: p.into(),
            real: guard::real(p),
            mode: m.mode() & 0o7777,
            modified: m.modified()?,
            extras: copy::xattrs(p, b"").unwrap_or_default(),
        })
    }

    /// Make it again, unless somebody has done so already. `true` if it was made.
    fn make(&self) -> io::Result<bool> {
        let (dir, name) = (self.real.parent().zip(self.real.file_name())).ok_or(io::ErrorKind::InvalidInput)?;
        let dir = Folder::reach(dir, None, true)?;
        match fs::create_dir(dir.path_of(name)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// What it was like. Last, as filling it changes the date.
    fn dress(&self) -> io::Result<()> {
        for (name, val) in &self.extras {
            // Some belong to the system, which has given it new ones already.
            let _ = rustix::fs::lsetxattr(&self.real, &**name, val, rustix::fs::XattrFlags::empty());
        }
        let d = fs::File::open(&self.real)?;
        d.set_permissions(fs::Permissions::from_mode(self.mode))?;
        d.set_modified(self.modified)
    }
}

impl Undo {
    /// Is there nothing to take back?
    pub fn is_empty(&self) -> bool {
        self.moved.is_empty()
            && self.created.is_empty()
            && self.trashed.is_empty()
            && self.modes.is_empty()
            && self.emptied.is_empty()
    }

    /// This is new. `None`: somebody was quicker, so it is not certain what is
    /// there. Then it is not touched later.
    pub(super) fn made(&mut self, p: PathBuf, id: Option<Identity>) {
        if let Some(id) = id {
            self.items.insert(p.clone(), id);
        }
        self.created.push(p);
    }

    /// This was moved.
    pub(super) fn went(&mut self, from: PathBuf, to: PathBuf, id: Option<Identity>) {
        if let Some(id) = id {
            self.items.insert(to.clone(), id);
        }
        if let Some(d) = from.parent()
            && !self.places.contains_key(d)
            && let Ok(real) = fs::canonicalize(d)
        {
            self.places.insert(d.into(), real);
        }
        self.moved.push((from, to));
    }

    /// The item that is meant, if it is still there.
    fn still(&self, p: &Path) -> io::Result<Identity> {
        match self.items.get(p) {
            Some(id) if id.still_at(p)? => Ok(*id),
            _ => Err(changed()),
        }
    }
}

/// How an operation ended.
#[derive(Debug, Default)]
pub struct Outcome {
    pub errors: Vec<Failure>,
    pub undo: Option<Undo>,
    pub cancelled: bool,
    /// Left out because the user said so.
    pub skipped: u64,
    /// So many files were another name of one that was copied as well, and are
    /// files of their own now, as the drive could not join them.
    pub apart: u64,
    /// New paths, so the view can select them.
    pub results: Vec<PathBuf>,
    /// Does only what has not worked.
    pub again: Option<Box<Op>>,
}

impl Outcome {
    /// Nothing was done at all.
    pub fn failed(p: &Path, msg: String) -> Self {
        Self { errors: vec![(p.into(), msg)], ..Self::default() }
    }
}

/// An error of the system, in words.
pub fn why(e: &io::Error) -> String {
    use io::ErrorKind as K;
    let known = match e.kind() {
        K::PermissionDenied => "You do not have permission to do this",
        K::StorageFull => "The drive is full",
        K::QuotaExceeded => "Your share of the drive is used up",
        K::ReadOnlyFilesystem => "The drive is read-only",
        K::NotFound => "It no longer exists",
        K::AlreadyExists => "An item with this name already exists",
        K::InvalidFilename => "The name or the path is too long for this drive",
        K::FileTooLarge => "The file is too large for this drive",
        K::ResourceBusy => "It is in use",
        K::ExecutableFileBusy => "It is a program that is running",
        K::StaleNetworkFileHandle
        | K::NotConnected
        | K::HostUnreachable
        | K::NetworkUnreachable
        | K::NetworkDown
        | K::TimedOut => "The server cannot be reached",
        _ => match e.raw_os_error() {
            Some(libc::EIO) => "The drive reported an error. It may be damaged or unplugged",
            Some(libc::ENODEV | libc::ENXIO | libc::ENOMEDIUM) => "The drive is gone",
            Some(libc::EINVAL) => {
                "This drive does not allow it. A name may have a character it cannot hold, such as : ? * or \""
            }
            Some(libc::EMFILE | libc::ENFILE) => "Too many files are open",
            Some(libc::ELOOP) => "The link leads in a circle",
            _ => {
                let s = e.to_string();
                return s.split(" (os error").next().unwrap_or(&s).to_string();
            }
        },
    };
    known.into()
}

/// The same, but our own explanations say more than the kind of the error.
pub fn explain(e: &io::Error) -> String {
    if e.raw_os_error().is_none() && e.get_ref().is_some() { e.to_string() } else { why(e) }
}

/// Which of these names already exist in the target folder.
pub fn conflicts(items: &[PathBuf], to: &Path) -> Vec<PathBuf> {
    items
        .iter()
        .filter(|i| i.parent() != Some(to))
        .filter_map(|i| Some(to.join(i.file_name()?)))
        .filter(|p| fs::symlink_metadata(p).is_ok())
        .collect()
}

/// Carry out an operation, start to finish. Blocks, so call it from a thread
/// with a large stack: folders can be nested thousands deep.
pub fn run(op: Op, progress: &Progress, flush: bool) -> Outcome {
    let (op, meant) = match op {
        Op::Exactly(op, meant) => (*op, meant),
        op => (op, Meant::new()),
    };
    let into = |items: Vec<PathBuf>, to: PathBuf| items.into_iter().map(|p| (p, to.clone())).collect();
    let out = match op {
        Op::Copy { items, to, conflict } => transfer(into(items, to), conflict, false, progress, flush, meant),
        Op::Move { items, to, conflict } => transfer(into(items, to), conflict, true, progress, flush, meant),
        Op::Transfer { pairs, moving, conflict } => transfer(pairs, conflict, moving, progress, flush, meant),
        Op::Link { items, to } => link(items, &to, progress),
        Op::Trash(items) => each(items, meant, progress, "Move to Trash", Op::Trash, |p, id, out, undo| {
            if let Some(msg) = protected(p) {
                out.errors.push((p.into(), msg));
                return Ok(());
            }
            undo.trashed.push(trash::trash_this(p, id)?);
            Ok(())
        }),
        Op::Delete(items) => {
            let (mut all, mut errors) = (Vec::new(), Vec::new());
            for p in items {
                match Seen::at(p.clone()) {
                    Ok(s) if meant.get(&p).is_some_and(|id| !id.still_at(&p).unwrap_or(false)) => {
                        errors.push((s.path, explain(&changed())));
                    }
                    Ok(s) => all.push(s),
                    Err(e) => errors.push((p, why(&e))),
                }
            }
            delete(all, errors, trash::Bins::default(), progress, &Op::DeleteThese)
        }
        Op::DeleteThese(items) => delete(items, Vec::new(), trash::Bins::default(), progress, &Op::DeleteThese),
        Op::EmptyTrash { items, drives } => empty_trash(items, drives, progress),
        Op::Restore { items, conflict } => {
            let mut decider = transfer::Decider::new(progress, conflict, items.len() > 1);
            each(
                items,
                meant,
                progress,
                "",
                move |items| Op::Restore { items, conflict },
                move |p, id, out, _| restore(p, id, &mut decider, out),
            )
        }
        Op::Access { root } => access(&root, progress),
        Op::Rename(list) => match exactly(&meant, list.iter().map(|l| &*l.0)).and_then(|()| rename_many(&list)) {
            Ok(u) => Outcome {
                results: u.moved.iter().map(|m| m.1.clone()).collect(),
                undo: Some(u).filter(|u| !u.is_empty()),
                ..Default::default()
            },
            Err(e) => Outcome::failed(list.first().map_or(Path::new(""), |l| &l.0), e),
        },
        Op::Unpack { items, to, own_folder } => unpack::unpack(items, &to, own_folder, progress, flush),
        Op::TakeOut { archive, names, to } => unpack::take_out(archive, names, &to, progress, flush),
        Op::Pack(m) => pack::pack(m, progress, flush),
        Op::Undo(u) => undo(u, progress),
        Op::Exactly(op, meant) => run(Op::Exactly(op, meant), progress, flush),
    };
    progress.set(Phase::Done);
    out
}

/// Are all of these still what was meant?
fn exactly<'a>(meant: &Meant, mut items: impl Iterator<Item = &'a Path>) -> Result<(), String> {
    let other = items.find(|p| meant.get(*p).is_some_and(|id| id.still_at(p).is_ok_and(|same| !same)));
    other.map_or(Ok(()), |p| Err(format!("“{}”: {}", super::fmt::name(p), changed())))
}

/// Do something with one item after the other. What fails is collected.
fn each(
    items: Vec<PathBuf>,
    mut meant: Meant,
    progress: &Progress,
    label: &str,
    again: impl FnOnce(Vec<PathBuf>) -> Op,
    mut f: impl FnMut(&Path, &Identity, &mut Outcome, &mut Undo) -> io::Result<()>,
) -> Outcome {
    let mut out = Outcome::default();
    let mut undo = Undo { label: label.into(), ..Default::default() };
    progress.total_items.store(items.len() as u64, Relaxed);
    progress.set(Phase::Working);
    let mut failed = Vec::new();
    for p in items {
        if progress.cancelled() {
            out.cancelled = true;
            break;
        }
        progress.say(&p);
        let id = match (Identity::at(&p), meant.get(&p)) {
            (Ok(now), Some(id)) if !id.same(&now) && !id.still_at(&p).unwrap_or(false) => {
                // Trying again would not be about what was meant.
                out.errors.push((p, explain(&changed())));
                progress.done_items.fetch_add(1, Relaxed);
                continue;
            }
            (now, _) => now,
        };
        if let Err(e) = id.and_then(|id| {
            meant.insert(p.clone(), id);
            f(&p, &id, &mut out, &mut undo)
        }) {
            if e.kind() != io::ErrorKind::NotFound {
                failed.push(p.clone());
            }
            out.errors.push((p, explain(&e)));
        }
        progress.done_items.fetch_add(1, Relaxed);
    }
    meant.retain(|p, _| failed.contains(p));
    out.again = (!failed.is_empty()).then(|| Box::new(again(failed).exactly(meant)));
    out.undo = (!undo.is_empty()).then_some(undo);
    out
}

fn link(items: Vec<PathBuf>, to: &Path, progress: &Progress) -> Outcome {
    if let Err(msg) = can_write(to) {
        return Outcome::failed(to, msg);
    }
    let dir = to.to_path_buf();
    // A link to nothing helps nobody, so each has to be there. Which item it is
    // does not matter: a link is to a name.
    each(
        items,
        Meant::new(),
        progress,
        "Make link",
        move |items| Op::Link { items, to: dir },
        |p, _, out, undo| {
            let mut at = to.join(p.file_name().unwrap_or_default());
            for _ in 0..100 {
                at = free_name(&at);
                match std::os::unix::fs::symlink(p, &at) {
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                        return Err(io::Error::other("This drive cannot hold links"));
                    }
                    r => {
                        r?;
                        let id = Identity::at(&at).ok().filter(|_| fs::read_link(&at).is_ok_and(|l| l == p));
                        undo.made(at.clone(), id);
                        out.results.push(at);
                        return Ok(());
                    }
                }
            }
            Err(io::ErrorKind::AlreadyExists.into())
        },
    )
}

/// Remove everything from the Trash that was there when it was asked about.
fn empty_trash(items: Vec<Seen>, drives: Vec<PathBuf>, progress: &Progress) -> Outcome {
    let bins = trash::Bins::of(&drives);
    let (items, other): (Vec<_>, Vec<_>) = items.into_iter().partition(|s| bins.hold(s));
    let errors = other.into_iter().map(|s| (s.path, "It is not in the Trash, so it was left alone".into())).collect();
    let out = delete(items, errors, bins, progress, &|items| Op::EmptyTrash { items, drives: drives.clone() });
    if !out.cancelled {
        trash::Bins::of(&drives).sweep();
    }
    out
}

/// `bins`: Trash folders that are known to be some.
fn delete(
    items: Vec<Seen>,
    errors: Vec<Failure>,
    mut bins: trash::Bins,
    progress: &Progress,
    again: &dyn Fn(Vec<Seen>) -> Op,
) -> Outcome {
    let mut out = Outcome { errors, ..Outcome::default() };
    let mut guard = guard::Guard::new();
    let mut work = Vec::new();
    for s in items {
        match guard.why(&s.path) {
            Some(msg) => out.errors.push((s.path, msg)),
            None => work.push(s),
        }
    }
    let mut e = erase::Eraser::new(work.iter().map(|s| &*s.path), progress);
    progress.set(Phase::Working);
    // All of them before the first one goes.
    let work: Vec<Seen> = work.into_iter().map(|s| bins.bind(s)).collect();
    let mut failed = Vec::new();
    for s in work {
        if progress.cancelled() {
            out.cancelled = true;
            break;
        }
        progress.say(&s.path);
        match s.certain() {
            Ok(true) => {}
            r => {
                let e = r.err().unwrap_or_else(changed);
                out.errors.push((s.path, explain(&e)));
                continue; // Trying again would not be about what was meant.
            }
        }
        // What the Trash knows about it goes with it, but nothing that only looks
        // like that. Afterwards nobody could tell any more.
        let record = bins.record(&s);
        if e.erase(&s) {
            if let Some(r) = record {
                let p = r.path();
                if let Err(e) = r.forget(&mut e.asides) {
                    let msg =
                        format!("The item is gone, but this note about it is still in the Trash: {}", explain(&e));
                    out.errors.push((p, msg));
                }
            }
        } else if let Ok(true) = s.id().still_at(&s.path) {
            out.cancelled = progress.cancelled();
            // Part of it may be gone, which counts as a change to it.
            failed.extend(s.again());
        }
    }
    out.errors.append(&mut e.errors);
    out.again = (!failed.is_empty() && !out.cancelled).then(|| Box::new(again(failed)));
    out
}

fn restore(now: &Path, id: &Identity, decider: &mut transfer::Decider<'_>, out: &mut Outcome) -> io::Result<()> {
    let meta = fs::symlink_metadata(now)?;
    let mut to = trash::way_back(now)?;
    let mut old = None;
    let mut anew = false;
    while let Ok(there) = fs::symlink_metadata(&to) {
        let choice = decider.decide(now, &meta, &to, &there, anew);
        // An answer can take a while, and it is about both of them.
        if !matches!(choice, Choice::Skip | Choice::Cancel) && !id.still_at(now)? {
            return Err(changed());
        }
        match choice {
            Choice::Skip => {
                out.skipped += 1;
                return Ok(());
            }
            Choice::Cancel => {
                decider.progress.cancel.store(true, Relaxed);
                out.cancelled = true;
                return Ok(());
            }
            Choice::Rename(n) if valid_name(&n).is_ok() => to = to.with_file_name(n),
            Choice::Rename(_) => {}
            Choice::Replace => {
                if let Some(msg) = protected(&to) {
                    return Err(io::Error::other(msg));
                }
                let shown = Identity::of(&there);
                if !shown.still_at(&to).unwrap_or(false) {
                    // The answer was about something else. Look again.
                    anew = true;
                    continue;
                }
                old = Some(trash::trash_this(&to, &shown)?);
                break;
            }
            // Two folders are not put together here: what was deleted at
            // another time may not belong with what is there now.
            Choice::KeepBoth | Choice::Merge => to = free_name(&to),
        }
    }
    let e = match trash::restore_as(now, &to, id) {
        Ok(at) => {
            out.results.push(at);
            return Ok(());
        }
        Err(e) => e,
    };
    // It did not work out, so what was to be replaced comes back.
    if let Some(t) = old
        && let Err(back) = trash::never_mind(&t)
    {
        let (e, back) = (explain(&e), explain(&back));
        return Err(io::Error::other(format!(
            "{e}. What it was to replace is in the Trash now, as it could not be put back: {back}"
        )));
    }
    Err(e)
}

/// Give one item other rights.
pub fn set_mode(p: &Path, mode: u32, label: &str) -> io::Result<Undo> {
    let id = Identity::at(p)?;
    let old = perms::set(p, mode)?;
    let mut undo = Undo { label: label.into(), modes: vec![(p.into(), old)], ..Default::default() };
    undo.items.insert(p.into(), id);
    Ok(undo)
}

fn access(root: &Path, progress: &Progress) -> Outcome {
    let mut out = Outcome::default();
    let mut undo = Undo { label: "Change permissions".into(), ..Default::default() };
    progress.set(Phase::Working);
    match fs::metadata(root) {
        Ok(m) => access_below(root, m.mode() & 0o7777, progress, &mut out, &mut undo),
        Err(e) => out.errors.push((root.into(), why(&e))),
    }
    out.undo = Some(undo).filter(|u| !u.is_empty());
    out
}

fn access_below(dir: &Path, like: u32, progress: &Progress, out: &mut Outcome, undo: &mut Undo) {
    let all = match fs::read_dir(dir) {
        Ok(d) => d,
        Err(e) => return out.errors.push((dir.into(), why(&e))),
    };
    for e in all.flatten() {
        if progress.cancelled() {
            out.cancelled = true;
            return;
        }
        let p = e.path();
        // What a link points to may be anywhere, so links are left alone.
        let Ok(m) = fs::symlink_metadata(&p) else { continue };
        if m.is_symlink() || !(m.is_dir() || m.is_file()) {
            continue;
        }
        let old = m.mode() & 0o7777;
        if m.is_dir() {
            // Its own rights may keep us out, so open it first and set what
            // was asked for when leaving.
            if old & 0o700 != 0o700 {
                let _ = perms::set(&p, old | 0o700);
            }
            access_below(&p, like, progress, out, undo);
        }
        let new = if m.is_dir() { old & 0o7000 | like & 0o777 } else { perms::inside(like, old) };
        // Also when nothing changes for a folder that had to be opened.
        if new != old || m.is_dir() && old & 0o700 != 0o700 {
            match perms::set(&p, new) {
                Ok(_) => {
                    undo.items.insert(p.clone(), Identity::of(&m));
                    undo.modes.push((p, old));
                }
                Err(e) => out.errors.push((p, why(&e))),
            }
        }
        progress.done_items.fetch_add(1, Relaxed);
        progress.total_items.fetch_add(1, Relaxed);
    }
}

/// Take something back. Everything is looked at once more first: only what is
/// still the item that was made or moved is touched, and it goes back only to
/// the folder it came from.
fn undo(u: Undo, progress: &Progress) -> Outcome {
    let mut out = Outcome::default();
    progress.total_items.store((u.moved.len() + u.created.len() + u.trashed.len() + u.modes.len()) as u64, Relaxed);
    progress.set(Phase::Working);
    let step = |out: &mut Outcome, p: &Path, r: io::Result<PathBuf>| {
        match r {
            Ok(p) => out.results.push(p),
            Err(e) => out.errors.push((p.to_path_buf(), explain(&e))),
        }
        progress.done_items.fetch_add(1, Relaxed);
    };
    let mut guard = guard::Guard::new();
    let mut allowed = |p: &Path| guard.why(p).map_or(Ok(()), |msg| Err(io::Error::other(msg)));
    // To the Trash rather than deleted: they may have been edited since.
    for p in u.created.iter().rev() {
        let r = u.still(p).and_then(|id| {
            allowed(p)?;
            trash::trash_this(p, &id)
        });
        step(&mut out, p, r.map(|t| t.original));
    }
    // The outermost first, as the others go into it.
    let mut again = Vec::new();
    for e in u.emptied.iter().rev() {
        match e.make() {
            Ok(true) => again.push(e),
            Ok(false) => {}
            Err(err) => out.errors.push((e.path.clone(), explain(&err))),
        }
    }
    let mut across: Vec<(PathBuf, PathBuf)> = Vec::new();
    let taken: HashSet<&PathBuf> = u.moved.iter().map(|m| &m.1).collect();
    if u.moved.iter().any(|(from, to)| taken.contains(from) || names::only_case(to, from)) {
        // Names that were swapped can only go back together, and these need a
        // step aside.
        let steps: Result<Vec<Step>, (PathBuf, String)> = u
            .moved
            .iter()
            .map(|(from, to)| {
                let id = u.still(to).and_then(|id| allowed(to).map(|()| id)).map_err(|e| (to.clone(), explain(&e)))?;
                Ok(Step { from: to.clone(), to: from.clone(), id })
            })
            .collect();
        let first = u.moved[0].1.clone();
        match steps.and_then(|s| names::change_names(s).map_err(|msg| (first, msg))) {
            Ok(_) => out.results.extend(u.moved.iter().map(|m| m.0.clone())),
            Err(e) => out.errors.push(e),
        }
        progress.done_items.fetch_add(u.moved.len() as u64, Relaxed);
    } else {
        for (from, to) in u.moved.iter().rev() {
            match u.still(to).and_then(|id| allowed(to).and_then(|()| go_back(&u, from, to, &id))) {
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => across.push((from.clone(), to.clone())),
                r => step(&mut out, to, r.map(|()| from.clone())),
            }
        }
    }
    for t in u.trashed.iter().rev() {
        step(&mut out, &t.now, trash::restore_this(t));
    }
    // Open all folders first, from the outermost one inwards, and only then give
    // each its old rights, which may shut us out again.
    for (p, mode) in u.modes.iter().rev().filter(|m| m.0.is_dir()) {
        if u.still(p).is_ok() {
            let _ = perms::set(p, mode | 0o700);
        }
    }
    for (p, mode) in &u.modes {
        if let Err(e) = u.still(p).and_then(|_| perms::set(p, *mode)) {
            out.errors.push((p.clone(), explain(&e)));
        }
        progress.done_items.fetch_add(1, Relaxed);
    }
    go_back_across(&u, across, progress, &mut out);
    // The innermost first, or it would change the date of the next one.
    for e in again.into_iter().rev() {
        if let Err(err) = e.dress() {
            out.errors.push((e.path.clone(), explain(&err)));
        }
    }
    out
}

/// The same for what was moved between drives: copy it back, then remove it from
/// where it is now. All of it in one go, as the drive has to be waited for after
/// each. `across`: where it was, and where it is.
fn go_back_across(u: &Undo, across: Vec<(PathBuf, PathBuf)>, progress: &Progress, out: &mut Outcome) {
    let (mut all, mut alone) = (Vec::new(), Vec::new());
    // Whether a folder is there again.
    let mut homes: HashMap<PathBuf, Result<(), String>> = HashMap::new();
    for (from, to) in across {
        let Some((dir, name)) = from.parent().zip(from.file_name()) else { continue };
        let home = u.places.get(dir).map_or(dir, |p| p).to_path_buf();
        // Makes the folder if it is gone, but only where it really was.
        let there = u.still(&to).map_err(|e| explain(&e)).and_then(|_| {
            let make = || Folder::reach(&home, None, true).map(drop).map_err(|e| explain(&e));
            homes.entry(home.clone()).or_insert_with(make).clone()
        });
        if let Err(msg) = there {
            out.errors.push((to, msg));
            progress.done_items.fetch_add(1, Relaxed);
            continue;
        }
        // One that had to get another name there gets its old one back, which can
        // be the name that yet another one has now. So these go one by one.
        let same = to.file_name() == Some(name);
        if same { all.push((from, to, home)) } else { alone.push((from, to, home)) }
    }
    for some in std::iter::once(all).chain(alone.into_iter().map(|one| vec![one])).filter(|l| !l.is_empty()) {
        let meant = some.iter().filter_map(|(_, to, _)| Some((to.clone(), *u.items.get(to)?))).collect();
        let pairs = some.iter().map(|(_, to, home)| (to.clone(), home.clone())).collect();
        let back = transfer(pairs, Conflict::KeepBoth, true, progress, false, meant);
        out.errors.extend(back.errors);
        out.cancelled |= back.cancelled;
        let mut now: HashMap<PathBuf, PathBuf> = back.undo.into_iter().flat_map(|u| u.moved).collect();
        for (from, to, home) in some {
            let Some(got) = now.remove(&to) else { continue };
            let meant = home.join(from.file_name().unwrap_or_default());
            let ok = got == meant || rename_new(&got, &meant).is_ok();
            out.results.push(if ok { from } else { got });
        }
        if out.cancelled {
            break;
        }
    }
}

/// Move one item back to where it was, on the same drive.
fn go_back(u: &Undo, from: &Path, to: &Path, id: &Identity) -> io::Result<()> {
    let (dir, name) = (from.parent().zip(from.file_name())).ok_or(io::ErrorKind::InvalidInput)?;
    let dir = u.places.get(dir).ok_or_else(changed)?;
    // The folder may have been removed since.
    let mut folder = Folder::reach(dir, None, true)?;
    rename_this(to, &folder.path_of(name), id).map(drop).inspect_err(|_| folder.unmake())
}

/// What an operation works with, to notice when two of them would get in each
/// other's way.
#[derive(Default, Debug)]
pub struct Touches {
    /// These go away or change.
    takes: Vec<PathBuf>,
    /// These have to stay as they are, with everything inside.
    reads: Vec<PathBuf>,
    /// Something new is put into these.
    into: Vec<PathBuf>,
}

impl Op {
    /// What it reads, changes and removes.
    pub fn touches(&self) -> Touches {
        let mut t = Touches::default();
        match self {
            Op::Copy { items, to, .. } | Op::Link { items, to } => {
                t.reads.clone_from(items);
                t.into.push(to.clone());
            }
            Op::Move { items, to, .. } => {
                t.takes.clone_from(items);
                t.into.push(to.clone());
            }
            Op::Transfer { pairs, moving, .. } => {
                let items = pairs.iter().map(|p| p.0.clone()).collect();
                if *moving {
                    t.takes = items
                } else {
                    t.reads = items
                }
                t.into = pairs.iter().map(|p| p.1.clone()).collect::<HashSet<_>>().into_iter().collect();
            }
            Op::Trash(items) | Op::Delete(items) | Op::Restore { items, .. } => t.takes.clone_from(items),
            Op::DeleteThese(items) | Op::EmptyTrash { items, .. } => {
                t.takes = items.iter().map(|s| s.path.clone()).collect()
            }
            Op::Access { root } => t.takes.push(root.clone()),
            Op::Rename(list) => t.takes = list.iter().map(|l| l.0.clone()).collect(),
            Op::Unpack { items, to, .. } => {
                t.reads.clone_from(items);
                t.into.push(to.clone());
            }
            Op::TakeOut { archive, to, .. } => {
                t.reads.push(archive.clone());
                t.into.push(to.clone());
            }
            Op::Pack(m) => {
                t.reads.clone_from(&m.items);
                t.into.extend(m.to.parent().map(Path::to_path_buf));
            }
            Op::Undo(u) => {
                t.takes = u
                    .created
                    .iter()
                    .chain(u.moved.iter().map(|m| &m.1))
                    .chain(u.trashed.iter().map(|t| &t.now))
                    .chain(u.modes.iter().map(|m| &m.0))
                    .cloned()
                    .collect();
                t.into = u.moved.iter().chain(&[]).filter_map(|m| m.0.parent().map(Path::to_path_buf)).collect();
            }
            Op::Exactly(op, _) => return op.touches(),
        }
        t
    }
}

impl Op {
    /// The same, but only for these items.
    pub(super) fn exactly(self, meant: Meant) -> Self {
        if meant.is_empty() { self } else { Op::Exactly(Box::new(self), meant) }
    }

    /// The items it takes away from where they are, unless it says itself which
    /// ones these are. While it waits for its turn, others can take their places.
    pub(super) fn takes(&self) -> Vec<PathBuf> {
        match self {
            Op::Move { items, .. } | Op::Trash(items) | Op::Delete(items) | Op::Restore { items, .. } => items.clone(),
            Op::Transfer { pairs, moving: true, .. } => pairs.iter().map(|p| p.0.clone()).collect(),
            Op::Rename(list) => list.iter().map(|l| l.0.clone()).collect(),
            _ => Vec::new(),
        }
    }

    /// The items that go to the Trash, if it does that.
    pub fn trashes(&self) -> &[PathBuf] {
        match self {
            Op::Trash(items) => items,
            Op::Exactly(op, _) => op.trashes(),
            _ => &[],
        }
    }

    /// The folder things come from and the one they go to, for showing. Only if
    /// it is the same one for all of them.
    pub fn places(&self) -> (Option<PathBuf>, Option<PathBuf>) {
        let t = self.touches();
        let one = |mut l: Vec<PathBuf>| {
            l.sort();
            l.dedup();
            if l.len() == 1 { l.pop() } else { None }
        };
        let from = t.takes.iter().chain(&t.reads).filter_map(|p| p.parent().map(Path::to_path_buf)).collect();
        (one(from), one(t.into))
    }

    /// What it means for the files if something has not worked.
    pub fn after(&self) -> &'static str {
        match self {
            Op::Copy { .. } | Op::Transfer { moving: false, .. } | Op::Link { .. } => {
                "Your original files were not changed, and nothing was overwritten."
            }
            Op::Move { .. } | Op::Transfer { moving: true, .. } => {
                "What is listed is still where it was. Nothing was overwritten."
            }
            Op::Trash(_) => "What is listed is still where it was.",
            Op::Delete(_) | Op::DeleteThese(_) | Op::EmptyTrash { .. } => {
                "What is listed was not deleted. Everything else is gone for good."
            }
            Op::Restore { .. } => "What is listed is still in the Trash.",
            Op::Access { .. } => "What is listed has the permissions it had before.",
            // The error itself says which names have changed, if any.
            Op::Rename(_) => "Nothing was overwritten.",
            Op::Unpack { .. } | Op::TakeOut { .. } => {
                "The archive itself was not changed, and nothing was overwritten."
            }
            Op::Pack(_) => "Your original files were not changed.",
            Op::Undo(_) => "What is listed was left as it is now.",
            Op::Exactly(op, _) => op.after(),
        }
    }
}

impl Touches {
    /// Would doing both at the same time be a mistake?
    pub fn clash(&self, other: &Touches) -> bool {
        let one = |a: &Touches, b: &Touches| {
            // Sorted sets, as there may be thousands on both sides.
            let held: HashSet<&Path> = b.takes.iter().chain(&b.reads).map(PathBuf::as_path).collect();
            let taken: HashSet<&Path> = a.takes.iter().map(PathBuf::as_path).collect();
            a.takes.iter().any(|p| p.ancestors().any(|q| held.contains(q)))
                || b.takes.iter().chain(&b.reads).chain(&b.into).any(|p| p.ancestors().any(|q| taken.contains(q)))
        };
        one(self, other) || one(other, self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_operations_that_disturb_each_other() {
        let p = |s: &str| PathBuf::from(s);
        let copy = |a: &str, b: &str| Op::Copy { items: vec![p(a)], to: p(b), conflict: Conflict::Ask }.touches();
        let mv = |a: &str, b: &str| Op::Move { items: vec![p(a)], to: p(b), conflict: Conflict::Ask }.touches();
        let del = |a: &str| Op::Delete(vec![p(a)]).touches();
        for (a, b) in [
            (mv("/a/x", "/b"), mv("/a/x", "/c")),
            (copy("/a", "/b"), del("/a")),
            (copy("/a", "/b"), del("/a/inside")),
            (copy("/a/inside", "/b"), del("/a")),
            (copy("/a", "/b/c"), del("/b")),
            (del("/a"), del("/a/b")),
        ] {
            assert!(a.clash(&b) && b.clash(&a), "{a:?} {b:?}");
        }
        for (a, b) in [
            (copy("/a", "/b"), copy("/a", "/b")),
            (copy("/a", "/b"), del("/b/other")),
            (mv("/a/x", "/b"), mv("/a/y", "/b")),
            (del("/a"), del("/ab")),
        ] {
            assert!(!a.clash(&b) && !b.clash(&a), "{a:?} {b:?}");
        }
    }

    #[test]
    fn errors_are_said_in_words() {
        for code in [
            libc::EACCES,
            libc::ENOSPC,
            libc::EROFS,
            libc::ENOENT,
            libc::EIO,
            libc::ENODEV,
            libc::ENAMETOOLONG,
            libc::EINVAL,
            libc::ESTALE,
            libc::EXDEV,
            libc::EDQUOT,
            libc::EFBIG,
            libc::EBUSY,
            libc::ETXTBSY,
            libc::EMFILE,
            libc::ELOOP,
            libc::EEXIST,
        ] {
            let s = why(&io::Error::from_raw_os_error(code));
            assert!(!s.contains("os error") && s.chars().next().is_some_and(char::is_uppercase), "{s}");
        }
    }
}
