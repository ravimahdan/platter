//! Copying and moving items into a folder, with all that can get in the way.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, Metadata};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use super::copy::{CANCELLED, Copied, Copier, SKIPPED, changed_meanwhile, is_full, measure};
use super::guard::{protected, real};
use super::names::{free_name, incomplete, valid_name};
use super::originals::{Original, STOPPED};
use super::{
    Choice, Clash, ClashSort, Conflict, Emptied, Kind, Meant, Op, Outcome, Phase, Progress, Question, Reply, Side,
    Undo, explain, why,
};
use crate::core::aside::Asides;
use crate::core::identity::{Identity, Stamp, changed, exact, rename_this};
use crate::core::unfinished::{NOT_OURS, temp_name};
use crate::core::{drives, fmt, trash};

/// Decides what happens when a name is taken: by a rule, or by asking.
pub(super) struct Decider<'a> {
    pub progress: &'a Progress,
    pub rule: Conflict,
    pub more: bool,
    /// Answers given "for all others too", each for its own sort of clash.
    always: Vec<(ClashSort, Choice)>,
}

fn side(p: &Path, m: &Metadata) -> Side {
    let kind = if m.is_dir() {
        Kind::Folder
    } else if m.is_symlink() {
        Kind::Link
    } else {
        Kind::File
    };
    Side { path: p.into(), kind, size: m.len(), modified: m.mtime() }
}

impl<'a> Decider<'a> {
    pub fn new(progress: &'a Progress, rule: Conflict, more: bool) -> Self {
        Self { progress, rule, more, always: Vec::new() }
    }

    /// `anew`: something else was there when this was asked before, so what was
    /// said then does not count.
    pub fn decide(&mut self, from: &Path, new: &Metadata, dest: &Path, old: &Metadata, anew: bool) -> Choice {
        match self.rule {
            Conflict::KeepBoth => return Choice::KeepBoth,
            Conflict::Replace => return Choice::Replace,
            Conflict::Skip => return Choice::Skip,
            Conflict::Merge if new.is_dir() && old.is_dir() => return Choice::Merge,
            Conflict::Merge => return Choice::KeepBoth,
            Conflict::Ask => {}
        }
        let clash = Clash { incoming: side(from, new), existing: side(dest, old), more: self.more };
        let sort = clash.sort();
        if let Some((_, c)) = self.always.iter().find(|a| a.0 == sort && !anew) {
            return c.clone();
        }
        match self.progress.ask(Question::Clash(clash)) {
            Reply::Clash { choice, all } => {
                if all && !matches!(choice, Choice::Rename(_) | Choice::Cancel) {
                    self.always.push((sort, choice.clone()));
                }
                choice
            }
            _ => Choice::Cancel,
        }
    }
}

/// The rest is not done either: stopped by the user, or the drive is full.
pub(super) struct Stop;

/// Everything is copied, and so much can be compared in a moment. Whoever stops
/// it then finds it finished, no matter when exactly that was.
const A_MOMENT: u64 = 256 << 20;

/// What to copy or move, and into which folder. The item is known by more than
/// its path, as another one can come to its place before its turn.
struct Work {
    from: PathBuf,
    into: PathBuf,
    id: Identity,
}

/// A drive that is written to.
struct Written {
    dir: PathBuf,
    /// Opened before anything is written. A drive reports each error only once,
    /// and to those who have been listening since before it.
    open: io::Result<File>,
    used: bool,
}

/// A folder whose contents went into another one.
struct Merged {
    /// The folder with the one it was merged into.
    into: PathBuf,
    was: Emptied,
    id: Identity,
}

struct Transfer<'a> {
    progress: &'a Progress,
    moving: bool,
    decider: Decider<'a>,
    copier: Copier<'a>,
    out: Outcome,
    undo: Undo,
    originals: Vec<Original>,
    /// Folders to remove if nothing is left in them. Innermost first.
    merged: Vec<Merged>,
    written: HashMap<u64, Written>,
    /// Left where it is because the user said so.
    left: HashSet<PathBuf>,
    again: Vec<(PathBuf, PathBuf)>,
    /// Which items somebody has decided to move. Trying again is about these.
    meant: Meant,
    asides: Asides,
}

pub(super) fn dev_of(p: &Path) -> Option<u64> {
    fs::metadata(p).ok().map(|m| m.dev())
}

/// Reasons not to write into this folder at all. Said once, instead of the
/// same thing for each of a thousand files.
pub(in crate::core) fn can_write(to: &Path) -> Result<(), String> {
    let name = fmt::name(to);
    match fs::metadata(to) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            return Err(format!("The folder “{name}” does not exist any more. Choose another one."));
        }
        Err(e) => return Err(format!("The folder “{name}” cannot be opened: {}", why(&e))),
        Ok(m) if !m.is_dir() => return Err(format!("“{name}” is not a folder.")),
        Ok(_) => {}
    }
    match rustix::fs::access(to, rustix::fs::Access::WRITE_OK) {
        Err(rustix::io::Errno::ROFS) => {
            Err(format!("“{name}” is on a drive that can only be read. Choose another folder."))
        }
        Err(rustix::io::Errno::ACCESS | rustix::io::Errno::PERM) => {
            Err(format!("You do not have permission to change “{name}”. Choose another folder, or open it as root."))
        }
        // Other answers mean little on servers; trying will tell.
        _ => Ok(()),
    }
}

/// Is there room, and can the drive hold files this large?
pub(in crate::core) fn has_room(to: &Path, need: u64, largest: u64) -> Result<(), String> {
    let Some(m) = drives::mount_of(&fs::canonicalize(to).unwrap_or_else(|_| to.into())) else { return Ok(()) };
    if matches!(m.fs.as_str(), "vfat" | "msdos") && largest > u32::MAX as u64 {
        return Err(format!(
            "This drive is formatted as FAT32, which cannot hold a file over 4 GB. The largest item is {}.",
            fmt::bytes(largest)
        ));
    }
    // These share data between copies, so the sizes say nothing about space.
    if matches!(m.fs.as_str(), "btrfs" | "xfs" | "bcachefs" | "zfs") {
        return Ok(());
    }
    if let Some(u) = drives::usage(to)
        && need > u.free
    {
        return Err(format!(
            "Not enough space: this needs {} and {} is free. Nothing was changed.",
            fmt::bytes(need),
            fmt::bytes(u.free)
        ));
    }
    Ok(())
}

/// Copy or move each item into the folder it is paired with.
pub(in crate::core) fn transfer(
    pairs: Vec<(PathBuf, PathBuf)>,
    conflict: Conflict,
    moving: bool,
    progress: &Progress,
    flush: bool,
    meant: Meant,
) -> Outcome {
    let label = if moving { "Move" } else { "Copy" };
    let mut t = Transfer {
        progress,
        moving,
        decider: Decider::new(progress, conflict, pairs.len() > 1),
        copier: Copier::new(progress, moving, flush),
        out: Outcome::default(),
        undo: Undo { label: label.into(), ..Default::default() },
        originals: Vec::new(),
        merged: Vec::new(),
        written: HashMap::new(),
        left: HashSet::new(),
        again: Vec::new(),
        meant,
        asides: Asides::default(),
    };
    let Some(work) = t.prepare(pairs) else {
        t.out.cancelled = progress.cancelled();
        return t.out;
    };
    progress.set(Phase::Working);
    let mut left = work.into_iter();
    for w in left.by_ref() {
        if t.item(&w.from, &w.into, true, w.id).is_ok() {
            continue;
        }
        // Asked to stop when all was done already does not count.
        t.out.cancelled = progress.cancelled();
        break;
    }
    if !t.out.cancelled {
        // The drive is full. What did not get its turn can be tried again.
        t.again.extend(left.map(|w| (w.from, w.into)));
    }
    t.finish(flush)
}

impl Transfer<'_> {
    fn fail(&mut self, p: &Path, to: &Path, mut msg: String) {
        // "It no longer exists" would sound as if the original were gone.
        let gone = why(&io::ErrorKind::NotFound.into());
        if let Some(rest) = msg.strip_prefix(&gone)
            && fs::symlink_metadata(to).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            && fs::symlink_metadata(p).is_ok()
        {
            msg = format!("The place it was to go to is gone. Was the drive unplugged?{rest}");
        }
        self.out.errors.push((p.into(), msg));
        self.again.push((p.into(), to.into()));
    }

    fn by_rename(&self, from: &Path, dir: &Path) -> bool {
        self.moving && fs::symlink_metadata(from).ok().map(|m| m.dev()) == dev_of(dir)
    }

    /// Look at everything before anything is written.
    fn prepare(&mut self, pairs: Vec<(PathBuf, PathBuf)>) -> Option<Vec<Work>> {
        let folders: std::collections::BTreeSet<PathBuf> = pairs.iter().map(|p| p.1.clone()).collect();
        for to in &folders {
            if let Err(msg) = can_write(to) {
                self.out.errors.push((to.clone(), msg));
                self.out.again = self.op_for(pairs);
                return None;
            }
        }
        let mut work: Vec<Work> = Vec::new();
        let (mut largest, mut copies) = (0, false);
        let mut once = HashSet::new();
        for (p, to) in pairs {
            let meta = match fs::symlink_metadata(&p) {
                Ok(m) => m,
                Err(e) => {
                    self.out.errors.push((p, why(&e)));
                    continue;
                }
            };
            let id = Identity::of(&meta);
            if self.moving {
                // Said some time ago, about what was there then.
                let meant = self.meant.entry(p.clone()).or_insert(id);
                if !meant.same(&id) && !meant.still_at(&p).unwrap_or(false) {
                    self.out.errors.push((p, explain(&changed())));
                    continue;
                }
            }
            let real_to = fs::canonicalize(&to).unwrap_or_else(|_| to.clone());
            if meta.is_dir() && fs::canonicalize(&p).is_ok_and(|real| real_to.starts_with(real)) {
                self.out.errors.push((p, "A folder cannot be placed inside itself".into()));
                continue;
            }
            if self.moving {
                if p.parent().is_some_and(|d| fs::canonicalize(d).is_ok_and(|d| d == real_to)) {
                    continue; // Already there.
                }
                if let Some(msg) = protected(&p) {
                    self.out.errors.push((p, msg));
                    continue;
                }
            }
            if self.by_rename(&p, &to) {
                self.progress.total_items.fetch_add(1, Relaxed);
            } else {
                if self.moving
                    && p.parent().is_some_and(|d| rustix::fs::access(d, rustix::fs::Access::WRITE_OK).is_err())
                {
                    let msg = "You do not have permission to remove it from where it is. Copy it instead";
                    self.out.errors.push((p, msg.into()));
                    continue;
                }
                let once = exact(&to.join("x")).then_some(&mut once);
                measure(&p, &meta, self.progress, &mut largest, once);
                copies = true;
            }
            work.push(Work { from: p, into: to, id });
        }
        if self.progress.cancelled() {
            return None;
        }
        if copies {
            let need = self.progress.total_bytes.load(Relaxed);
            for to in &folders {
                if let Err(msg) = has_room(to, need, largest) {
                    self.out.errors.push((to.clone(), msg));
                    self.out.again = self.op_for(work.into_iter().map(|w| (w.from, w.into)).collect());
                    return None;
                }
            }
        }
        Some(work)
    }

    /// The operation that does what is missing.
    fn op_for(&self, pairs: Vec<(PathBuf, PathBuf)>) -> Option<Box<Op>> {
        let meant: Meant = pairs.iter().filter_map(|(p, _)| Some((p.clone(), *self.meant.get(p)?))).collect();
        let op = Op::Transfer { pairs, moving: self.moving, conflict: Conflict::Ask };
        (!meant.is_empty() || matches!(&op, Op::Transfer { pairs, .. } if !pairs.is_empty()))
            .then(|| Box::new(op.exactly(meant)))
    }

    /// Left out on purpose: its share of the work counts as done.
    fn leave_out(&mut self, p: &Path, dir: &Path, meta: &Metadata, renaming: bool) {
        self.out.skipped += 1;
        self.left.insert(p.into());
        if renaming {
            self.progress.done_items.fetch_add(1, Relaxed);
            return;
        }
        let q = Progress::default();
        let once = exact(&dir.join("x")).then_some(&mut self.copier.spent);
        measure(p, meta, &q, &mut 0, once);
        self.progress.done_items.fetch_add(q.total_items.load(Relaxed), Relaxed);
        self.progress.done_bytes.fetch_add(q.total_bytes.load(Relaxed), Relaxed);
    }

    /// One item into one folder. `top`: chosen by the user, not found inside a
    /// folder that is being merged. `id`: which item was there then.
    fn item(&mut self, from: &Path, dir: &Path, top: bool, mut id: Identity) -> Result<(), Stop> {
        if self.progress.cancelled() {
            return Err(Stop);
        }
        self.progress.say(from);
        if self.moving {
            self.meant.insert(from.into(), id);
        }
        let mut meta = match fs::symlink_metadata(from) {
            Ok(m) => m,
            Err(e) => {
                self.fail(from, dir, why(&e));
                return Ok(());
            }
        };
        // To copy, whatever is there now is just as good.
        if self.moving && !id.same(&Identity::of(&meta)) && !id.still_at(from).unwrap_or(false) {
            self.out.errors.push((from.into(), explain(&changed())));
            return Ok(());
        }
        id = Identity::of(&meta);
        let Some(name) = from.file_name() else { return Ok(()) };
        let renaming = self.by_rename(from, dir);
        let mut dest = dir.join(name);
        let mut replace = None;
        let mut anew = false;
        while let Ok(old) = fs::symlink_metadata(&dest) {
            // The item itself, perhaps reached through a link to the folder. A
            // file with several names is only the same if the place is, too.
            let same = (meta.dev(), meta.ino()) == (old.dev(), old.ino());
            if same && (meta.is_dir() || meta.nlink() == 1 || real(from) == real(&dest)) {
                if self.moving {
                    self.leave_out(from, dir, &meta, renaming);
                    self.out.skipped -= 1;
                    return Ok(());
                }
                dest = free_name(&dest); // Copying onto itself makes a second one.
                break;
            }
            let shown = Identity::of(&old);
            let choice = self.decider.decide(from, &meta, &dest, &old, anew);
            // An answer can take a while, and it is about both of them.
            if !matches!(choice, Choice::Skip | Choice::Cancel) && !id.still_at(from).unwrap_or(false) {
                if self.moving {
                    self.out.errors.push((from.into(), explain(&changed())));
                    return Ok(());
                }
                meta = match fs::symlink_metadata(from) {
                    Ok(m) => m,
                    Err(e) => {
                        self.fail(from, dir, why(&e));
                        return Ok(());
                    }
                };
                id = Identity::of(&meta);
                anew = true;
                continue;
            }
            if matches!(choice, Choice::Replace | Choice::Merge) && !shown.still_at(&dest).unwrap_or(false) {
                // The answer was about something else. Look again.
                anew = true;
                continue;
            }
            match choice {
                Choice::Skip => {
                    self.leave_out(from, dir, &meta, renaming);
                    return Ok(());
                }
                Choice::Merge if meta.is_dir() && old.is_dir() => return self.merge(from, &id, &dest, renaming, top),
                Choice::KeepBoth | Choice::Merge => {
                    dest = free_name(&dest);
                    break;
                }
                // Goes round once more, as that name may be taken as well.
                Choice::Rename(n) if valid_name(&n).is_ok() => dest = dir.join(n),
                Choice::Rename(_) => {}
                Choice::Replace => {
                    if real(from).starts_with(real(&dest)) {
                        self.fail(from, dir, "It is inside the folder it would replace. Nothing was changed".into());
                        return Ok(());
                    }
                    if let Some(msg) = protected(&dest) {
                        self.fail(from, dir, format!("The old one cannot be replaced. {msg}"));
                        return Ok(());
                    }
                    replace = Some(shown);
                    break;
                }
                Choice::Cancel => {
                    self.progress.cancel.store(true, Relaxed);
                    return Err(Stop);
                }
            }
        }
        if renaming {
            match self.place(from, &id, &mut dest, replace) {
                Ok(id) => {
                    self.progress.done_items.fetch_add(1, Relaxed);
                    self.undo.went(from.into(), dest.clone(), id);
                    if top {
                        self.out.results.push(dest);
                    }
                    return Ok(());
                }
                // Same device number but still separate, as with bind mounts.
                Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
                Err(e) => {
                    self.fail(from, dir, explain(&e));
                    return Ok(());
                }
            }
        }
        self.by_copy(from, &id, dir, dest, replace, top)
    }

    fn by_copy(
        &mut self,
        from: &Path,
        which: &Identity,
        dir: &Path,
        mut dest: PathBuf,
        replace: Option<Identity>,
        top: bool,
    ) -> Result<(), Stop> {
        let dev = dev_of(dir);
        if let Some(dev) = dev {
            self.written.entry(dev).or_insert_with(|| Written { dir: dir.into(), open: File::open(dir), used: false });
        }
        // Built under another name, so that nobody takes it for finished.
        let temp = temp_name(&dest);
        let olds = self.undo.trashed.len();
        let (before, flaws) = (self.copier.errors.len(), self.copier.flaws.len());
        let mut copied = self.copier.copy(from, which, &temp, dest.file_name().unwrap_or_default());
        let mut id = None;
        if let Ok(how) = copied {
            let r = match self.copier.copies.id(&temp) {
                None => Err(io::ErrorKind::NotFound.into()),
                Some(made) if how == Copied::Whole => self.place(&temp, &made, &mut dest, replace),
                // Not what was asked for, so nothing is replaced by it.
                Some(made) => {
                    dest = incomplete(&dest);
                    self.place(&temp, &made, &mut dest, None)
                }
            };
            match r {
                Ok(i) => id = i,
                Err(e) => copied = Err(e),
            }
        }
        let parts = self.copier.parts.as_mut().map(std::mem::take).unwrap_or_default();
        let how = match copied {
            Ok(how) => how,
            Err(e) => {
                let left = self.copier.copies.remove(&temp);
                if let Ok(Some(kept)) = &left {
                    self.out.errors.push((kept.clone(), NOT_OURS.into()));
                }
                if self.progress.cancelled() || e.to_string() == CANCELLED {
                    return Err(Stop);
                }
                if e.to_string() == SKIPPED {
                    self.out.skipped += 1;
                    self.left.insert(from.into());
                    return Ok(());
                }
                let mut msg = explain(&e);
                if left.is_err() && fs::symlink_metadata(&temp).is_ok() {
                    msg += &format!(". An unfinished copy called “{}” could not be removed", fmt::name(&temp));
                }
                self.fail(from, dir, msg);
                return if is_full(&e) { Err(Stop) } else { Ok(()) };
            }
        };
        self.copier.copies.over(&temp);
        self.copier.published(&dest);
        if let Some(w) = dev.and_then(|d| self.written.get_mut(&d)) {
            w.used = true;
        }
        if top {
            self.out.results.push(dest.clone());
        }
        if how == Copied::Unsure {
            self.fail(from, dir, changed_meanwhile(&dest));
            self.undo.made(dest, id);
            return Ok(());
        }
        // Where the things that are missing inside it belong.
        for (p, _) in &self.copier.errors[before..] {
            if let Some(into) = p.strip_prefix(from).ok().and_then(Path::parent) {
                self.again.push((p.clone(), dest.join(into)));
            }
        }
        if !self.moving {
            self.undo.made(dest, id);
        } else if self.copier.errors.len() == before && self.copier.flaws.len() == flaws {
            let placed = Stamp::at(&dest).ok();
            let replaced = self.undo.trashed.len() > olds;
            self.originals.push(Original { from: from.into(), dest, into: dir.into(), id, placed, replaced, parts });
        } else {
            self.out
                .errors
                .push((from.into(), "Not everything in it could be copied, so the original was kept as it is".into()));
            self.undo.made(dest, id);
        }
        Ok(())
    }

    /// Swap the finished item in. What it replaces goes to the Trash. Returns
    /// which item is there now, if that is certain.
    fn place(
        &mut self,
        made: &Path,
        id: &Identity,
        dest: &mut PathBuf,
        replace: Option<Identity>,
    ) -> io::Result<Option<Identity>> {
        let mut old = None;
        if let Some(shown) = replace {
            match shown.still_at(dest) {
                Ok(true) => {
                    old = Some(trash::trash_this(dest, &shown).map_err(|e| {
                        io::Error::other(format!(
                            "The old one could not be moved to the Trash, so it was not replaced: {}",
                            explain(&e)
                        ))
                    })?);
                }
                Ok(false) => {
                    return Err(io::Error::other(
                        "Something else has come to its place in the meantime, so nothing was replaced",
                    ));
                }
                // Nothing to replace any more.
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        let mut r = Err(io::ErrorKind::AlreadyExists.into());
        for _ in 0..100 {
            r = rename_this(made, dest, id);
            match &r {
                // Someone took the name in the meantime.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => *dest = free_name(dest),
                _ => break,
            }
        }
        match (r, old) {
            (Ok(now), old) => {
                self.undo.trashed.extend(old);
                Ok(now)
            }
            (Err(e), None) => Err(e),
            // It did not work out, so the old one comes back.
            (Err(e), Some(t)) => match trash::never_mind(&t) {
                Ok(()) => Err(e),
                Err(back) => {
                    log::warn!("{:?} is still in the Trash: {back}", t.original);
                    self.undo.trashed.push(t);
                    if e.kind() == io::ErrorKind::CrossesDevices {
                        return Err(e); // Goes on by copying.
                    }
                    let (e, back) = (explain(&e), explain(&back));
                    Err(io::Error::other(format!(
                        "{e}. The old one is in the Trash now, as it could not be put back: {back}"
                    )))
                }
            },
        }
    }

    /// Put what is in one folder into another one that is already there.
    fn merge(&mut self, from: &Path, id: &Identity, dest: &Path, renaming: bool, top: bool) -> Result<(), Stop> {
        // As it is before anything is taken out of it, for Undo.
        let was = self.moving.then(|| Emptied::of(from));
        // Which items are in it now. What comes to their places later was not
        // there when somebody agreed to this.
        let list = || -> io::Result<Vec<(PathBuf, Identity)>> {
            let mut all = Vec::new();
            for e in fs::read_dir(from)? {
                let p = e?.path();
                match Identity::at(&p) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    r => all.push((p, r?)),
                }
            }
            if id.still_at(from)? { Ok(all) } else { Err(changed()) }
        };
        let mut all = match list() {
            Ok(v) => v,
            Err(e) => {
                self.fail(from, dest.parent().unwrap_or(dest), explain(&e));
                return Ok(());
            }
        };
        all.sort_by(|a, b| a.0.cmp(&b.0));
        if renaming {
            self.progress.total_items.fetch_add(all.len() as u64, Relaxed);
        }
        let more = self.decider.more;
        self.decider.more |= all.len() > 1;
        for (p, id) in all {
            self.item(&p, dest, false, id)?;
        }
        self.decider.more = more;
        self.progress.done_items.fetch_add(1, Relaxed);
        if let Some(Ok(was)) = was {
            self.merged.push(Merged { into: dest.parent().unwrap_or(dest).into(), was, id: *id });
        }
        if top {
            self.out.results.push(dest.into());
        }
        Ok(())
    }

    /// The originals go last, once the copies are known to be on the disk.
    fn finish(mut self, flush: bool) -> Outcome {
        let mut safe = true;
        let written: Vec<Written> = std::mem::take(&mut self.written).into_values().filter(|w| w.used).collect();
        if !self.originals.is_empty() || flush && !written.is_empty() {
            // Without this a USB copy says "done" with gigabytes still unwritten.
            self.progress.set(Phase::Flushing);
            for w in written {
                if let Err(e) = w.open.and_then(|f| Ok(rustix::fs::syncfs(&f)?)) {
                    let msg = format!(
                        "The drive reported a write error: {}. Check the copies before you rely on them",
                        why(&e)
                    );
                    self.out.errors.push((w.dir, msg));
                    safe = false;
                }
            }
        }
        // Every one of them is compared with its copy before it goes.
        let originals = std::mem::take(&mut self.originals);
        let much: u64 = originals.iter().map(Original::size).sum();
        if safe && !originals.is_empty() {
            self.progress.to_check.store(much, Relaxed);
            self.progress.set(Phase::Checking);
        }
        for o in originals {
            self.leave(o, safe, much <= A_MOMENT);
        }
        self.out.apart = self.copier.apart;
        self.out.errors.append(&mut self.copier.errors);
        self.out.errors.append(&mut self.copier.flaws);
        self.clear_away();
        let again = std::mem::take(&mut self.again);
        self.out.again = self.op_for(again);
        self.out.undo = (!self.undo.is_empty()).then_some(self.undo);
        self.out
    }

    /// Remove an original that has been copied to another drive, or say why not.
    /// `anyway`: also if somebody stops it now.
    fn leave(&mut self, mut o: Original, safe: bool, anyway: bool) {
        if !safe {
            self.out.errors.push((o.from, "Copied, but the original was kept because of the write error".into()));
            self.undo.made(o.dest, o.id);
            return;
        }
        // Nothing can stop this one. What was put aside by then is back again.
        let shortly = Progress::default();
        let stopped = |bad: &[super::Failure]| bad.iter().any(|b| b.1 == STOPPED);
        let mut bad = o.check(self.progress);
        if anyway && stopped(&bad) {
            bad = o.check(&shortly);
        }
        let mut gone = false;
        if bad.is_empty() {
            bad = o.remove(self.progress, &mut self.asides);
            if anyway && stopped(&bad) {
                bad = o.remove(&shortly, &mut self.asides);
            }
            // Of a single file, either all is gone or nothing.
            gone = bad.is_empty() || o.parts.len() != 1 || !o.is_there();
        } else if !bad.iter().any(|b| b.0 == o.from) {
            // Nothing is removed of it, so nothing has to be put together again.
            let msg = "Not everything in it was copied for certain, so the original was kept as it is";
            bad.push((o.from.clone(), msg.into()));
        }
        self.out.cancelled |= stopped(&bad);
        if stopped(&bad) && !gone && o.is_whole() {
            // Stopped, so all of it is as it was before, as if it had been stopped
            // while it was copied.
            let made = o.made();
            match o.id.map(|id| self.copier.copies.take_back(&o.dest, &id, &o.from, made)) {
                Some(Ok(kept)) => {
                    self.out.results.retain(|p| *p != o.dest);
                    self.left.insert(o.from);
                    self.out.errors.extend(kept.map(|k| (k, NOT_OURS.into())));
                    return;
                }
                Some(Err(e)) => log::warn!("a copy could not be taken back: {e}"),
                None => {}
            }
        }
        if bad.is_empty() {
            self.undo.went(o.from, o.dest, o.id);
        } else if gone {
            // No Undo: of what is gone here, the copy is the only one.
            self.left.insert(o.from);
        } else {
            self.again.push((o.from, o.into));
            self.undo.made(o.dest, o.id);
        }
        self.out.errors.append(&mut bad);
    }

    /// Folders that were merged into others go if nothing is left in them.
    fn clear_away(&mut self) {
        // What has a reason to be there still, and one the user knows.
        let mut known = std::mem::take(&mut self.left);
        known.extend(self.out.errors.iter().map(|e| e.0.clone()));
        for m in std::mem::take(&mut self.merged) {
            let p = m.was.path.clone();
            // Looked at first, so that it does not even step aside for nothing.
            let r = match fs::read_dir(&p).map(|mut d| d.next().is_some()) {
                Ok(true) => Err(io::ErrorKind::DirectoryNotEmpty.into()),
                _ => self.asides.take(&p, &m.id, None).and_then(|a| self.asides.remove(a)),
            };
            match r {
                Ok(()) => self.undo.emptied.push(m.was),
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) if e.kind() == io::ErrorKind::DirectoryNotEmpty => {
                    let new = fs::read_dir(&p).is_ok_and(|d| d.flatten().any(|e| !known.contains(&e.path())));
                    if new {
                        let msg = "Something was added to it while it was being moved. That was left where it is";
                        self.out.errors.push((p.clone(), msg.into()));
                    }
                }
                Err(e) => {
                    let msg = format!("Everything in it was moved, but the folder is still there: {}", explain(&e));
                    self.fail(&p, &m.into, msg);
                }
            }
            known.insert(p);
        }
    }
}
