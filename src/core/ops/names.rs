//! Names: renaming, finding a free one, and making new files and folders.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::{self, Metadata};
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::guard::{Guard, protected};
use super::originals::{Says, give_up};
use super::{Progress, Undo, why};
use crate::core::aside::Asides;
use crate::core::identity::{Identity, Stamp, arrived, exact, rename_this};
use crate::core::unfinished::{self, Names, Step, temp_name};

/// Rename, but fail instead of replacing something that is already there.
pub fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    rename_or_copy(from, to).map(drop)
}

/// The same. If the drive could only do it by copying, this says which item the
/// copy is.
pub(in crate::core) fn rename_or_copy(from: &Path, to: &Path) -> io::Result<Option<Identity>> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    use rustix::io::Errno;
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(None),
        // Some file systems (NTFS through FUSE among them) lack the flag.
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => without_flag(from, to),
        Err(e) => Err(e.into()),
    }
}

/// The same where the file system cannot promise it by itself. To look first
/// and rename then is not enough: whatever somebody puts there in between would
/// be replaced, and lost. So the name is taken in a way that fails if it is
/// taken already, which every file system has for new names.
fn without_flag(from: &Path, to: &Path) -> io::Result<Option<Identity>> {
    let meta = fs::symlink_metadata(from)?;
    if meta.is_dir() {
        return folder_without_flag(from, to).map(|()| None);
    }
    // A second name for the same thing, then away with the first.
    match fs::hard_link(from, to) {
        Ok(()) => return leave_old_name(from, to, &meta).map(|()| None),
        // No second names here, as on FAT and many servers.
        Err(e) if unsupported(&e) => {}
        Err(e) => return Err(e),
    }
    if meta.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(from)?, to)?;
        let id = Identity::at(to)?;
        return leave_old_name(from, to, &meta).map(|()| Some(id));
    }
    if meta.is_file() {
        return file_without_links(from, to, &meta).map(Some);
    }
    Err(cannot_promise())
}

/// Does this drive have no second names for files?
fn unsupported(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(libc::EPERM | libc::EOPNOTSUPP | libc::ENOSYS | libc::EMLINK | libc::EINVAL))
}

fn cannot_promise() -> io::Error {
    io::Error::other("This drive cannot do that without the risk of replacing something. Copy it instead")
}

/// Everything is at its new place. Remove the old name, but only if it still is
/// a name of the same item. If that does not work, the new one goes again.
fn leave_old_name(from: &Path, to: &Path, meta: &Metadata) -> io::Result<()> {
    let old = Identity::of(meta);
    let new = Identity::at(to);
    let mut asides = Asides::default();
    match asides.take(from, &old, None).and_then(|a| asides.remove(a)) {
        Ok(()) => Ok(()),
        // Taken away or used for something else in the meantime.
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) if old.still_at(from).is_ok_and(|same| !same) => Ok(()),
        Err(e) => {
            // Ours, unless somebody has put another item there.
            if let Ok(a) = new.and_then(|n| asides.take(to, &n, None)) {
                let _ = asides.remove(a);
            }
            Err(e)
        }
    }
}

/// A folder can take the place of an empty one, and of nothing else. So make an
/// empty one, which fails if the name is taken.
pub(in crate::core) fn folder_without_flag(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    let first = match fs::rename(from, to) {
        Ok(()) => return Ok(()),
        Err(e) => e,
    };
    // Removes it only if nobody has put anything into it.
    fs::remove_dir(to)?;
    if !unsupported(&first) && !matches!(first.raw_os_error(), Some(libc::EEXIST | libc::ENOTEMPTY)) {
        return Err(first);
    }
    // Some servers refuse even that. Without the empty one, a folder still
    // cannot replace a file, or a folder with something in it.
    fs::rename(from, to).map_err(|e| match e.raw_os_error() {
        Some(libc::EEXIST | libc::ENOTEMPTY | libc::ENOTDIR) => io::ErrorKind::AlreadyExists.into(),
        _ => e,
    })
}

/// Only copying is left. The new file is made in a way that never replaces one,
/// and the old one goes when all of it has arrived.
///
/// Until then nobody else may do more with the new one than with the old one. So
/// it begins closed to all others, and if it cannot be given the same rights, or
/// anything else goes wrong, the old one stays and the new one goes.
fn file_without_links(from: &Path, to: &Path, meta: &Metadata) -> io::Result<Identity> {
    let mut src = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(from)?;
    let before = Stamp::of(meta);
    let quite = |now: &Stamp| before.id.same(&now.id) && before.alike(now) && before.touched == now.touched;
    if !quite(&Stamp::of(&src.metadata()?)) {
        return Err(changed_now());
    }
    let mut dst = fs::OpenOptions::new().read(true).write(true).create_new(true).mode(0o600).open(to)?;
    let mut last = Stamp::of(&dst.metadata()?);
    let r = fill_like(&mut src, &mut dst, from, to, meta, &mut last)
        .and_then(|()| if quite(&Stamp::of(&src.metadata()?)) { Ok(()) } else { Err(changed_now()) });
    drop((src, dst));
    let r = r.and_then(|()| {
        // Compares both once more, as an edit can keep the size and the date, and
        // lets the old one go only if they are the same.
        let says = Says::at(from);
        give_up(from, to, (&before, &last), false, (says, says), &Progress::default(), &mut Asides::default())
            .map_err(|_| changed_now())
    });
    match r {
        Ok(_) => Ok(last.id),
        Err(e) => {
            // What others have written to the new one meanwhile is not ours.
            let mut asides = Asides::default();
            if Stamp::at(to).is_ok_and(|now| last.untouched(&now) || !exact(to) && last.roughly(&now)) {
                let _ = asides.take(to, &last.id, None).and_then(|a| asides.remove(a));
            }
            Err(e)
        }
    }
}

fn changed_now() -> io::Error {
    io::Error::other("Another program changed it in the meantime")
}

/// Contents, rights, tags and date. `last`: how it looks each time after
/// something was done to it here.
fn fill_like(
    src: &mut fs::File,
    dst: &mut fs::File,
    from: &Path,
    to: &Path,
    meta: &Metadata,
    last: &mut Stamp,
) -> io::Result<()> {
    if (dst.metadata()?.uid(), dst.metadata()?.gid()) != (meta.uid(), meta.gid()) {
        // It would belong to somebody else.
        return Err(cannot_promise());
    }
    let r = io::copy(src, dst).and_then(|_| {
        for (name, val) in
            super::copy::xattrs(from, b"user.")?.into_iter().chain(super::copy::xattrs(from, b"system.posix_acl_")?)
        {
            rustix::fs::lsetxattr(to, &*name, &val, rustix::fs::XattrFlags::empty())?;
        }
        // Drives without second names mostly have no rights either: all files
        // have the same. Then there is nothing to set.
        let mode = |m: &Metadata| m.mode() & 0o7777;
        if mode(&dst.metadata()?) != mode(meta) {
            dst.set_permissions(fs::Permissions::from_mode(mode(meta)))?;
            if mode(&dst.metadata()?) != mode(meta) {
                return Err(io::Error::other("This drive cannot keep its permissions. Copy it instead"));
            }
        }
        match meta.modified().and_then(|t| dst.set_modified(t)) {
            Err(e) if !super::copy::cannot_hold(&e, exact(to)) => return Err(e),
            _ => {}
        }
        dst.sync_all()
    });
    *last = Stamp::of(&dst.metadata()?);
    r?;
    if last.len != meta.len() { Err(changed_now()) } else { Ok(()) }
}

/// The name of a file before and from its ending on.
fn split(name: &[u8], is_dir: bool) -> (&[u8], &[u8]) {
    let cut = if is_dir {
        name.len()
    } else if let Some(i) = memchr::memmem::rfind(name, b".tar.").filter(|i| *i > 0) {
        i
    } else {
        memchr::memrchr(b'.', name).filter(|i| *i > 0).unwrap_or(name.len())
    };
    name.split_at(cut)
}

/// Put together again with something in between.
fn joined(stem: &[u8], add: &str, ext: &[u8]) -> OsString {
    let tail = [add.as_bytes(), ext].concat();
    // File names are limited to 255 bytes.
    let mut keep = stem.len().min(255usize.saturating_sub(tail.len()));
    while keep > 0 && keep < stem.len() && stem[keep] & 0xC0 == 0x80 {
        keep -= 1;
    }
    OsString::from_vec([&stem[..keep], &tail[..]].concat())
}

/// What a copy is called that may not have all of the file in it.
pub(super) fn incomplete(path: &Path) -> PathBuf {
    marked(path, " (incomplete)", false)
}

/// The same name with a remark in it, or the next one that is free.
pub(in crate::core) fn marked(path: &Path, remark: &str, is_dir: bool) -> PathBuf {
    let (stem, ext) = split(path.file_name().unwrap_or_default().as_bytes(), is_dir);
    free_name(&path.with_file_name(joined(stem, remark, ext)))
}

/// `report.pdf` -> `report_2.pdf`, `report_3.pdf`, ... until one is free.
pub fn free_name(path: &Path) -> PathBuf {
    if fs::symlink_metadata(path).is_err() {
        return path.to_path_buf();
    }
    let name = path.file_name().unwrap_or_default().as_bytes();
    let is_dir = fs::symlink_metadata(path).is_ok_and(|m| m.is_dir());
    let (mut stem, ext) = split(name, is_dir);
    // "report_2.pdf" continues to "report_3.pdf", not "report_2_2.pdf". But only
    // next to "report.pdf": "IMG_1234.jpg" has its number from a camera, and
    // "IMG_1235.jpg" would look like the next picture.
    let mut n = 2u64;
    if let Some(sp) = memchr::memrchr(b'_', stem)
        && let Some(k) = std::str::from_utf8(&stem[sp + 1..]).ok().and_then(|s| s.parse::<u64>().ok())
        && (2..100_000).contains(&k)
        && stem[sp + 1] != b'0'
        && sp > 0
        && fs::symlink_metadata(path.with_file_name(joined(&stem[..sp], "", ext))).is_ok()
    {
        stem = &stem[..sp];
        n = k + 1;
    }
    loop {
        let p = path.with_file_name(joined(stem, &format!("_{n}"), ext));
        if fs::symlink_metadata(&p).is_err() {
            return p;
        }
        n += 1;
    }
}

/// Give something finished its real name, or the next one that is free. Says
/// where it is, and which item that is if nobody was quicker.
pub(in crate::core) fn publish(made: &Path, id: &Identity, want: &Path) -> io::Result<(PathBuf, Option<Identity>)> {
    let mut at = free_name(want);
    let mut r = Err(io::ErrorKind::AlreadyExists.into());
    for _ in 0..100 {
        r = rename_this(made, &at, id);
        match &r {
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => at = free_name(want),
            _ => break,
        }
    }
    r.map(|id| (at, id))
}

/// Can a file be called this at all? If not, the reason.
pub fn valid_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() {
        Err("Type a name.")
    } else if name == "." || name == ".." {
        Err("This name is reserved.")
    } else if name.contains('/') || name.contains('\0') {
        Err("A name cannot contain a slash.")
    } else if name.len() > 255 {
        Err("This name is too long.")
    } else {
        Ok(())
    }
}

/// What is easy to overlook in a name that is allowed. Said after the fact, as
/// Linux takes any name and there may be a reason for it.
pub fn odd_name(name: &str) -> Option<&'static str> {
    if name.chars().all(char::is_whitespace) {
        Some("Its name is only spaces, so it looks as if it had none.")
    } else if name.starts_with('.') {
        Some("Its name starts with a dot, so it is hidden. Ctrl+H shows hidden files.")
    } else if name.starts_with(char::is_whitespace) || name.ends_with(char::is_whitespace) {
        Some("Its name starts or ends with a space, which is easy to miss.")
    } else if name.chars().any(char::is_control) {
        Some("Its name has an invisible character in it, such as a line break.")
    } else if name.starts_with('-') {
        Some("Its name starts with a hyphen. Some commands in a terminal take that for an option.")
    } else {
        None
    }
}

/// The name of an item as it is shown. Not always the real one: a name may
/// have bytes that are no text.
fn shown(p: &Path) -> std::borrow::Cow<'_, str> {
    p.file_name().unwrap_or(p.as_os_str()).to_string_lossy()
}

/// On a drive that takes "a" and "A" for the same name, the new one looks taken,
/// by the item itself. Linux then does nothing at all when it is told to rename
/// it, and calls that done. So it has to have another name in between.
pub(super) fn only_case(from: &Path, to: &Path) -> bool {
    if from == to || from.parent() != to.parent() || shown(from).to_lowercase() != shown(to).to_lowercase() {
        return false;
    }
    let (Ok(a), Ok(b)) = (fs::symlink_metadata(from), fs::symlink_metadata(to)) else { return false };
    // And not two names of one file. A folder cannot have two.
    (a.dev(), a.ino()) == (b.dev(), b.ino()) && (a.is_dir() || a.nlink() == 1)
}

/// Give an item a new name in its folder. Never replaces another one.
pub fn rename(path: &Path, name: &str) -> Result<Undo, String> {
    valid_name(name)?;
    if name == shown(path) {
        // Left as it was. Writing back what was shown could change it.
        return Ok(Undo::default());
    }
    let to = path.with_file_name(name);
    if to == path {
        return Ok(Undo::default());
    }
    if let Some(msg) = protected(path) {
        return Err(msg);
    }
    let id = Identity::at(path).map_err(|e| why(&e))?;
    let mut undo = Undo { label: "Rename".into(), ..Default::default() };
    let id = if only_case(path, &to) {
        change_names(vec![Step { from: path.into(), to: to.clone(), id }])?.last().map(|s| s.id)
    } else {
        rename_or_copy(path, &to).map_err(|e| super::explain(&e))?.or_else(|| arrived(&to, &id))
    };
    undo.went(path.to_path_buf(), to, id);
    Ok(undo)
}

/// Rename several at once. Works also when names are swapped or move along by
/// one. If anything fails, everything done so far is put back.
pub fn rename_many(list: &[(PathBuf, String)]) -> Result<Undo, String> {
    let mut todo: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (p, name) in list {
        valid_name(name)?;
        let to = if *name == shown(p) { p.clone() } else { p.with_file_name(name) };
        if !seen.insert(to.clone()) {
            return Err(format!("Two items would both be called “{name}”."));
        }
        if to != *p {
            todo.push((p.clone(), to));
        }
    }
    let mut guard = Guard::new();
    if let Some((p, msg)) = todo.iter().find_map(|(p, _)| Some((p, guard.why(p)?))) {
        return Err(format!("“{}”: {msg}", shown(p)));
    }
    let leaving: std::collections::HashSet<&PathBuf> = todo.iter().map(|t| &t.0).collect();
    let taken =
        |from: &Path, to: &PathBuf| !leaving.contains(to) && fs::symlink_metadata(to).is_ok() && !only_case(from, to);
    if let Some((_, to)) = todo.iter().find(|(from, to)| taken(from, to)) {
        return Err(format!("“{}” already exists.", shown(to)));
    }
    drop(leaving);
    let mut all = Vec::with_capacity(todo.len());
    for (from, to) in todo {
        let id = Identity::at(&from).map_err(|e| format!("“{}”: {}. Nothing was renamed.", shown(&from), why(&e)))?;
        all.push(Step { from, to, id });
    }
    let names: Vec<_> = all.iter().map(|s| (s.from.clone(), s.to.clone())).collect();
    let now: HashMap<PathBuf, Identity> = change_names(all)?.into_iter().map(|s| (s.to, s.id)).collect();
    let mut undo = Undo { label: "Rename".into(), ..Default::default() };
    for (from, to) in names {
        let id = now.get(&to).copied();
        undo.went(from, to, id);
    }
    Ok(undo)
}

/// The same in two steps, with a hidden name in between.
fn around(s: &Step) -> (Step, Step) {
    let hidden = temp_name(&s.from);
    (Step { to: hidden.clone(), ..s.clone() }, Step { from: hidden, ..s.clone() })
}

/// In which order this can be done. Where names go round in a circle, one item
/// steps aside first, under a hidden name. `true` if any does.
fn in_order(all: Vec<Step>) -> (Vec<Step>, bool) {
    // Every name is left by one item at most, and taken by one at most. So from
    // each item, one way leads to the one that has to go before it.
    let at: HashMap<PathBuf, usize> = all.iter().enumerate().map(|(i, s)| (s.from.clone(), i)).collect();
    let (mut done, mut order, mut aside) = (vec![false; all.len()], Vec::with_capacity(all.len()), false);
    for first in 0..all.len() {
        let mut way = Vec::new();
        let mut next = Some(first);
        while let Some(i) = next.filter(|i| !done[*i]) {
            done[i] = true;
            way.push(i);
            next = at.get(&all[i].to).copied();
        }
        if way.len() > 1 && next == Some(first) {
            aside = true;
            let (away, back) = around(&all[first]);
            order.push(away);
            order.extend(way[1..].iter().rev().map(|i| all[*i].clone()));
            order.push(back);
            continue;
        }
        for s in way.iter().rev().map(|i| &all[*i]) {
            if only_case(&s.from, &s.to) {
                aside = true;
                order.extend(<[Step; 2]>::from(around(s)));
            } else {
                order.push(s.clone());
            }
        }
    }
    (order, aside)
}

/// All of these or none. Returns what was done, with the items as they are now.
pub(super) fn change_names(all: Vec<Step>) -> Result<Vec<Step>, String> {
    let (mut steps, aside) = in_order(all);
    // While an item is aside under a hidden name, it would be lost from view if
    // the app was killed. So what is going on is written down before.
    let note = if aside {
        let n = Names::begin(&steps).map_err(|e| {
            let why = why(&e);
            format!("Nothing was renamed, as it could not be written down for the case of a crash: {why}")
        })?;
        Some(n)
    } else {
        None
    };
    for i in 0..steps.len() {
        let s = &steps[i];
        let e = match rename_this(&s.from, &s.to, &s.id) {
            Ok(now) => {
                unfinished::copied(&mut steps, i, now);
                continue;
            }
            Err(e) => e,
        };
        // The names people know, not the hidden one.
        let name = steps.iter().find(|o| o.id == s.id).map_or(&s.from, |o| &o.from);
        let mut msg = format!("“{}”: {}. ", shown(name), super::explain(&e));
        let stuck = unfinished::take_back(&mut steps[..i]);
        if stuck.is_empty() {
            if let Some(n) = note {
                n.over();
            }
            return Err(msg + "Nothing was renamed.");
        }
        // The note stays, so the next start tries once more.
        msg += "Not everything could be put back:";
        for (s, e) in &stuck {
            let name = steps.iter().find(|o| o.id == s.id).map_or(&s.from, |o| &o.from);
            msg += &format!(" “{}” is called “{}” now ({}).", shown(name), shown(&s.to), super::explain(e));
        }
        if note.is_some() {
            msg += " Platter tries again when it starts the next time.";
        }
        return Err(msg);
    }
    if let Some(n) = note {
        n.over();
    }
    Ok(steps)
}

/// Make a folder or a file. Never replaces anything.
pub fn create(dir: &Path, name: &str, folder: bool, contents: &[u8], program: bool) -> Result<(PathBuf, Undo), String> {
    valid_name(name)?;
    let p = dir.join(name);
    let id = make(&p, folder, contents, program).map_err(|e| why(&e))?;
    Ok(created(p, folder, id))
}

/// The same, but with the next free name if this one is taken, also when
/// somebody takes it at this very moment.
pub fn create_free(
    dir: &Path,
    name: &str,
    folder: bool,
    contents: &[u8],
    program: bool,
) -> Result<(PathBuf, Undo), String> {
    valid_name(name)?;
    for _ in 0..100 {
        let p = free_name(&dir.join(name));
        match make(&p, folder, contents, program) {
            Ok(id) => return Ok(created(p, folder, id)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(why(&e)),
        }
    }
    Err(why(&io::ErrorKind::AlreadyExists.into()))
}

fn make(p: &Path, folder: bool, contents: &[u8], program: bool) -> io::Result<Identity> {
    if folder {
        fs::create_dir(p)?;
        return Identity::at(p);
    }
    let mut f =
        fs::OpenOptions::new().write(true).create_new(true).mode(if program { 0o777 } else { 0o666 }).open(p)?;
    let id = Identity::of(&f.metadata()?);
    f.write_all(contents).inspect_err(|_| {
        // Half a document is worse than none.
        if id.still_at(p).unwrap_or(false) {
            let _ = fs::remove_file(p);
        }
    })?;
    Ok(id)
}

fn created(p: PathBuf, folder: bool, id: Identity) -> (PathBuf, Undo) {
    let mut undo = Undo { label: if folder { "New folder" } else { "New file" }.into(), ..Default::default() };
    undo.made(p.clone(), arrived(&p, &id));
    (p, undo)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// FAT, NTFS and many servers cannot promise not to replace anything.
    #[test]
    fn nothing_is_replaced_without_help_of_the_drive() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        fs::write(p("a"), "a").unwrap();
        fs::write(p("b"), "b").unwrap();
        fs::create_dir(p("dir")).unwrap();
        for from in ["a", "dir"] {
            assert_eq!(without_flag(&p(from), &p("b")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        }
        assert_eq!(fs::read_to_string(p("b")).unwrap(), "b");
        without_flag(&p("a"), &p("c")).unwrap();
        without_flag(&p("dir"), &p("dir2")).unwrap();
        assert!(!p("a").exists() && !p("dir").exists() && p("dir2").is_dir());
        assert_eq!(fs::read_to_string(p("c")).unwrap(), "a");
        assert_eq!(without_flag(&p("gone"), &p("x")).unwrap_err().kind(), io::ErrorKind::NotFound);
    }
}
