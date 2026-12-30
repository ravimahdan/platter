//! What the second independent verification found (N01 to N15 in
//! `NEW_DEFECTS_AND_REGRESSIONS.md` of that audit). Those that need a call of the
//! system to fail or to take long are in `faults.rs`, those about the installer
//! in `installer.rs`, and N12 is in `audit.rs`.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, Write};
use std::os::unix::fs::{FileExt, MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::channel;
use std::time::Duration;

use platter::core::jobs::{Event, Jobs};
use platter::core::ops::{Choice, Conflict, Op, Outcome, Progress, Question, Reply};
use platter::core::{trash, unfinished};

mod common;
use common::*;

fn uid() -> u32 {
    rustix::process::getuid().as_raw()
}

fn answer(choice: Choice) -> Reply {
    Reply::Clash { choice, all: false }
}

/// Everything below a folder: what it is, what is in it, and which item it is.
fn all(d: &Path) -> BTreeMap<PathBuf, (u32, u64, i64, Vec<u8>)> {
    let mut v = BTreeMap::new();
    let mut open = vec![d.to_path_buf()];
    while let Some(p) = open.pop() {
        let m = fs::symlink_metadata(&p).unwrap();
        let text = if m.is_symlink() {
            fs::read_link(&p).unwrap().into_os_string().into_encoded_bytes()
        } else if m.is_file() {
            fs::read(&p).unwrap()
        } else {
            open.extend(fs::read_dir(&p).unwrap().map(|e| e.unwrap().path()));
            Vec::new()
        };
        v.insert(p.strip_prefix(d).unwrap().to_path_buf(), (m.mode(), m.ino(), m.mtime(), text));
    }
    v
}

/// Is there a file with just this text somewhere, under a name that can be seen?
fn visible(d: &Path, what: &str) -> bool {
    all(d).iter().any(|(p, x)| x.3 == what.as_bytes() && !p.to_string_lossy().contains(".platter-"))
}

/// Bytes that are nowhere the same.
fn noise(len: usize) -> Vec<u8> {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    let mut v = Vec::with_capacity(len + 8);
    while v.len() < len {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.extend(x.to_le_bytes());
    }
    v.truncate(len);
    v
}

// ------------------------------------------------------ N01: whose Trash it is

/// The Trash of a drive, which here is just a folder.
fn bin_of(drive: &Path) -> PathBuf {
    drive.join(format!(".Trash-{}", uid()))
}

fn record(bin: &Path, name: &str) -> PathBuf {
    put(
        &bin.join(format!("info/{name}.trashinfo")),
        &format!("[Trash Info]\nPath=was/{name}\nDeletionDate=2026-01-01T00:00:00\n"),
    )
}

fn drive_with(names: &[&str]) -> (tempfile::TempDir, PathBuf) {
    let d = setup();
    let bin = bin_of(d.path());
    for n in names {
        put(&bin.join("files").join(n), "in the trash");
        record(&bin, n);
    }
    (d, bin)
}

fn empty(bins: &[PathBuf], drive: &Path) -> Outcome {
    let (items, _) = trash::everything(bins);
    go(Op::EmptyTrash { items, drives: vec![drive.into()] })
}

#[test]
fn n01_a_trash_that_leads_elsewhere_is_never_emptied() {
    for which in ["the trash", "files", "info", "above files"] {
        let (d, bin) = drive_with(&["old"]);
        // Somebody's documents, with names as in a Trash.
        let docs = setup();
        for p in ["old", "files/old", "sub/deep", "info/old.trashinfo", "old.trashinfo", "thesis"] {
            put(&docs.path().join(p), "only here");
        }
        let (from, to) = match which {
            "the trash" | "above files" => (bin.clone(), docs.path().to_path_buf()),
            w => (bin.join(w), docs.path().to_path_buf()),
        };
        fs::rename(&from, from.with_extension("before")).unwrap();
        if which == "above files" {
            // The Trash is real, but `files` leads there through another link.
            fs::create_dir(&bin).unwrap();
            symlink(&to, bin.join("hop")).unwrap();
            symlink("hop/files", bin.join("files")).unwrap();
        } else {
            symlink(&to, &from).unwrap();
        }
        let before = all(docs.path());
        // With the list the window makes, and with the path as it is. The Trash of
        // the home folder is in that list as well, and other tests are using it.
        let mut listed = trash::all_trashes([d.path().to_path_buf()].into_iter());
        listed.retain(|b| *b != trash::home_trash());
        empty(&listed, d.path());
        let o = empty(std::slice::from_ref(&bin), d.path());
        assert_eq!(all(docs.path()), before, "{which}: {:?}", o.errors);
        // Nor by deleting single items that are shown as if they were in it.
        go(Op::Delete(vec![bin.join("files/thesis")]));
        if which == "info" {
            go(Op::Delete(vec![bin.join("files/old")]));
        }
        assert_eq!(
            all(docs.path()).keys().filter(|p| p.ends_with("old.trashinfo")).count(),
            2,
            "{which}: a record of somebody else is gone"
        );
    }
}

#[test]
fn n01_the_trash_is_changed_after_it_was_shown() {
    for with in ["a link", "a folder", "only files"] {
        let (d, bin) = drive_with(&["one", "two"]);
        let docs = d.path().join("docs");
        put(&docs.join("files/one"), "only here");
        put(&docs.join("files/two"), "only here");
        // This is what somebody has seen and agreed to.
        let (items, errors) = trash::everything(std::slice::from_ref(&bin));
        assert!(errors.is_empty() && items.len() == 2);
        if with == "only files" {
            fs::rename(bin.join("files"), bin.join("shown")).unwrap();
            fs::rename(docs.join("files"), bin.join("files")).unwrap();
        } else {
            fs::rename(&bin, d.path().join("shown")).unwrap();
            if with == "a link" { symlink(&docs, &bin).unwrap() } else { fs::rename(&docs, &bin).unwrap() }
        }
        let o = go(Op::EmptyTrash { items, drives: vec![d.path().into()] });
        assert_eq!(all(d.path()).values().filter(|x| x.3 == b"only here").count(), 2, "{with}: {:?}", o.errors);
        assert!(!o.errors.is_empty(), "{with}: nobody was told that nothing was removed");
    }
}

/// The real thing goes on working, also if a drive is known under two paths.
#[test]
fn n01_a_real_trash_is_emptied_once() {
    let (d, bin) = drive_with(&["one", "two"]);
    put(&bin.join("files/folder/in/it"), "in the trash");
    record(&bin, "folder");
    let docs = put(&d.path().join("docs/one"), "only here");
    // A link that was thrown away goes itself, and not what it points to.
    symlink(docs.parent().unwrap(), bin.join("files/link")).unwrap();
    record(&bin, "link");
    let other = d.path().parent().unwrap().join(format!("{}-alias", d.path().file_name().unwrap().to_str().unwrap()));
    symlink(d.path(), &other).unwrap();
    let (items, errors) = trash::everything(&[bin.clone(), bin_of(&other)]);
    fs::remove_file(&other).unwrap();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(items.len(), 4, "each once");
    let o = go(Op::EmptyTrash { items, drives: vec![d.path().into()] });
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    assert_eq!((names(&bin.join("files")), names(&bin.join("info"))), (vec![], vec![]));
    assert_eq!(text(docs), "only here");
}

// ------------------------------------------------------- N02: whose record it is

#[test]
fn n02_deleting_a_file_leaves_records_of_others_alone() {
    let d = setup();
    // A project that has such folders, for whatever reason. Also one named just
    // as the Trash of a drive.
    for (k, dir) in
        ["Trash", "project/Trash", &format!(".Trash-{}", uid()), &format!(".Trash/{}", uid())].into_iter().enumerate()
    {
        let top = d.path().join(format!("{k}")).join(dir);
        let side = put(&top.join("info/a.trashinfo"), "UNRELATED");
        for n in ["a", "b"] {
            put(&top.join("files").join(n), "selected");
        }
        let before = all(&top.join("info"));
        let o = go(Op::Delete(vec![top.join("files/a"), top.join("files/b")]));
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(names(&top.join("files")), Vec::<String>::new());
        assert_eq!((text(&side), all(&top.join("info"))), ("UNRELATED".into(), before), "{dir}");
    }
    // One in the real Trash still takes its record along, and no other.
    let f = put(&d.path().join("f"), "1");
    let g = put(&d.path().join("g"), "2");
    let at = |p: &Path| go(Op::Trash(vec![p.into()])).undo.unwrap().trashed[0].now.clone();
    let (f, g) = (at(&f), at(&g));
    let o = go(Op::Delete(vec![f.clone()]));
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    assert!(!f.exists() && trash::info(&f).is_none());
    assert!(g.exists() && trash::info(&g).is_some());
}

// --------------------------------------- N03, N04: others are at work in a copy

/// The part that runs in a process of its own, to be killed. Does nothing when
/// it is run like the others.
#[test]
fn worker() {
    let Some(d) = std::env::var_os("PLATTER_TEST_DIR").map(PathBuf::from) else { return };
    let far = std::env::var_os("PLATTER_TEST_FAR").map(PathBuf::from).unwrap();
    let p = Progress::default();
    std::thread::scope(|s| {
        s.spawn(|| {
            if reached(&p, bytes(4 << 20)) {
                println!("{}", if halt(&p) { "ready" } else { "too late" });
                std::io::stdout().flush().unwrap();
            }
        });
        let o = platter::core::ops::run(
            Op::Copy { items: vec![d.join("folder")], to: far, conflict: Conflict::Ask },
            &p,
            false,
        );
        println!("it ended: {:?}", o.errors);
    });
}

fn part_in(d: &Path) -> PathBuf {
    let n = names(d).into_iter().find(|n| n.starts_with(".platter-")).expect("an unfinished copy");
    d.join(n)
}

/// What somebody else does in the unfinished copy of the folder. All of it has
/// to be there afterwards, somewhere.
fn meddle(part: &Path, how: &str) {
    match how {
        "a file is added" => drop(put(&part.join("added"), "UNRELATED")),
        "one is added deeper" => drop(put(&part.join("sub/added"), "UNRELATED")),
        "a folder is added" => drop(put(&part.join("their/own"), "UNRELATED")),
        "a copy is replaced" => {
            fs::remove_file(part.join("sub/small")).unwrap();
            put(&part.join("sub/small"), "UNRELATED");
        }
        // Just as long, and with the same date.
        "a copy is changed" => {
            let p = part.join("sub/small");
            let was = fs::metadata(&p).unwrap();
            let f = fs::File::options().write(true).open(&p).unwrap();
            f.write_all_at(b"UNRELATED", 0).unwrap();
            f.set_modified(was.modified().unwrap()).unwrap();
        }
        "a folder is replaced" => {
            fs::rename(part.join("sub"), part.with_file_name("their sub")).unwrap();
            put(&part.join("sub/small"), "UNRELATED");
        }
        how => panic!("{how}"),
    }
}

const MEDDLING: [&str; 6] = [
    "a file is added",
    "one is added deeper",
    "a folder is added",
    "a copy is replaced",
    "a copy is changed",
    "a folder is replaced",
];

/// Folders in here, in the order in which they are read and copied. What is put
/// into them does not change that.
fn in_order(d: &Path, names: &[&str]) -> Vec<PathBuf> {
    names.iter().for_each(|n| fs::create_dir_all(d.join(n)).unwrap());
    fs::read_dir(d).unwrap().map(|e| e.unwrap().path()).collect()
}

/// A folder of which the small thing is copied first, and then the large one.
fn folder(d: &Path) -> PathBuf {
    let f = d.join("folder");
    for k in 0.. {
        assert!(k < 200, "no name comes later than another here");
        let order = in_order(&f, &[&format!("large {k}"), "sub"]);
        if order[0].ends_with("sub") {
            fs::write(order[1].join("zz big"), noise(32 << 20)).unwrap();
            break;
        }
        fs::remove_dir_all(&f).unwrap();
    }
    put(&f.join("sub/small"), "123456789");
    f
}

#[test]
fn n03_cancelling_keeps_what_others_have_put_into_a_copy() {
    for how in MEDDLING {
        for moving in [false, true] {
            in_time(|| {
                let d = setup();
                let Some(far) = elsewhere(d.path()) else { return Some(()) };
                let from = folder(d.path());
                let before = all(&from);
                let (items, to, conflict) = (vec![from.clone()], far.path().to_path_buf(), Conflict::Ask);
                let op = if moving { Op::Move { items, to, conflict } } else { Op::Copy { items, to, conflict } };
                let p = Progress::default();
                let o = while_paused(op, &p, bytes(4 << 20), || {
                    meddle(&part_in(far.path()), how);
                    p.cancel.store(true, Relaxed);
                })?;
                let id = format!("{how}, moving: {moving}");
                assert!(o.cancelled, "{id}");
                assert!(visible(far.path(), "UNRELATED"), "{id}: lost: {:?}", names(far.path()));
                // It is said where that is, and what is ours is gone.
                let left =
                    o.errors.iter().find(|e| e.0.starts_with(far.path())).unwrap_or_else(|| panic!("{id}: not said"));
                assert!(visible(&left.0, "UNRELATED"), "{id}: {left:?}");
                assert!(
                    !all(far.path()).keys().any(|p| p.ends_with("zz big")),
                    "{id}: the unfinished file takes up room"
                );
                assert_eq!(all(&from), before, "{id}");
                Some(())
            });
        }
    }
}

#[test]
fn n03_starting_again_after_a_crash_keeps_what_others_have_put_into_a_copy() {
    for how in MEDDLING {
        in_time(|| {
            let d = setup();
            let Some(far) = elsewhere(d.path()) else { return Some(()) };
            let from = folder(d.path());
            let before = all(&from);
            let mut c = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["worker", "--exact", "--nocapture", "--test-threads=1"])
                .env("PLATTER_TEST_DIR", d.path())
                .env("PLATTER_TEST_FAR", far.path())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            let out = std::io::BufReader::new(c.stdout.take().unwrap());
            // What it says about that is in one line with what the tests say.
            let said = out
                .lines()
                .map_while(Result::ok)
                .find_map(|l| ["ready", "too late"].into_iter().find(|s| l.contains(s)));
            c.kill().unwrap();
            c.wait().unwrap();
            if said.expect("the worker never got to the middle") == "too late" {
                return None;
            }
            let part = part_in(far.path());
            meddle(&part, how);
            let t = unfinished::tidy();
            assert!(visible(far.path(), "UNRELATED"), "{how}: lost: {:?} {t:?}", names(far.path()));
            no_leftovers(far.path());
            assert!(!all(far.path()).keys().any(|p| p.ends_with("zz big")), "{how}: the unfinished file takes up room");
            assert_eq!(all(&from), before, "{how}");
            // Once is enough: what was kept is not touched again.
            let now = all(far.path());
            unfinished::tidy();
            assert_eq!(all(far.path()), now, "{how}");
            Some(())
        });
    }
}

/// And with nobody else around nothing at all stays.
#[test]
fn n03_a_copy_nobody_has_touched_is_removed_completely() {
    in_time(|| {
        let d = setup();
        let Some(far) = elsewhere(d.path()) else { return Some(()) };
        let from = folder(d.path());
        symlink("sub/small", from.join("a link")).unwrap();
        fs::set_permissions(from.join("sub"), fs::Permissions::from_mode(0o500)).unwrap();
        let p = Progress::default();
        let op = Op::Copy { items: vec![from.clone()], to: far.path().into(), conflict: Conflict::Ask };
        let o = while_paused(op, &p, bytes(4 << 20), || p.cancel.store(true, Relaxed))?;
        fs::set_permissions(from.join("sub"), fs::Permissions::from_mode(0o700)).unwrap();
        assert!(o.cancelled && o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(names(far.path()), Vec::<String>::new());
        Some(())
    });
}

#[test]
fn n04_an_original_goes_only_if_its_copy_is_the_same() {
    for inside in [false, true] {
        for same_date in [false, true] {
            in_time(|| {
                let d = setup();
                let Some(far) = elsewhere(d.path()) else { return Some(()) };
                let whole = noise(32 << 20);
                let item = d.path().join(if inside { "dir" } else { "f" });
                let f = if inside { item.join("f") } else { item.clone() };
                fs::create_dir_all(f.parent().unwrap()).unwrap();
                fs::write(&f, &whole).unwrap();
                let op = Op::Move { items: vec![item.clone()], to: far.path().into(), conflict: Conflict::Ask };
                let o = while_paused(op, &Progress::default(), bytes(4 << 20), || {
                    let part = part_in(far.path());
                    let part = if inside { part.join("f") } else { part };
                    let was = fs::metadata(&part).unwrap();
                    assert!(was.len() >= 4 << 20);
                    let w = fs::File::options().write(true).open(part).unwrap();
                    w.write_all_at(b"FOREIGN", 1000).unwrap();
                    if same_date {
                        w.set_modified(was.modified().unwrap()).unwrap();
                    }
                })?;
                let id = format!("in a folder: {inside}, date put back: {same_date}");
                assert!(fs::read(&f).is_ok_and(|b| b == whole), "{id}: the only good version is gone");
                assert!(!o.errors.is_empty(), "{id}: nobody was told");
                // What the other program has written is not thrown away either.
                assert!(all(far.path()).values().any(|x| x.3.get(1000..1007) == Some(b"FOREIGN")), "{id}");
                no_leftovers(far.path());
                Some(())
            });
        }
    }
}

/// The copy is finished and has its real name, and others are still copied.
#[test]
fn n04_a_copy_that_is_changed_while_others_are_moved() {
    in_time(|| {
        let d = setup();
        let Some(far) = elsewhere(d.path()) else { return Some(()) };
        let first = put(&d.path().join("first"), "ORIGINAL");
        let big = d.path().join("second");
        fs::write(&big, noise(32 << 20)).unwrap();
        let op = Op::Move { items: vec![first.clone(), big], to: far.path().into(), conflict: Conflict::Ask };
        let at = far.path().join("first");
        let o = while_paused(op, &Progress::default(), bytes(4 << 20), || {
            let was = fs::metadata(&at).unwrap();
            fs::write(&at, "CHANGED!").unwrap();
            fs::File::options().write(true).open(&at).unwrap().set_modified(was.modified().unwrap()).unwrap();
        })?;
        assert_eq!((text(&first), text(&at)), ("ORIGINAL".into(), "CHANGED!".into()));
        assert_eq!(o.errors.len(), 1, "{:?}", o.errors);
        assert!(far.path().join("second").exists());
        Some(())
    });
}

/// While a program is started, it has all our files open for a moment, also
/// those that are written. That is no reason to keep an original.
#[test]
fn moving_works_while_programs_are_started() {
    let d = setup();
    let Some(far) = elsewhere(d.path()) else { return };
    let from = d.path().join("from");
    let over = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        for _ in 0..3 {
            s.spawn(|| {
                while !over.load(Relaxed) {
                    std::process::Command::new("true").status().unwrap();
                }
            });
        }
        let r = std::panic::catch_unwind(|| {
            // Small ones, as the last look comes right after the last write.
            for i in 0..1500 {
                put(&from, "x");
                let o = mv(&[&from], far.path(), Conflict::Ask);
                assert!(o.errors.is_empty(), "the {i}th: {:?}", o.errors);
                fs::remove_file(far.path().join("from")).unwrap();
            }
        });
        over.store(true, Relaxed);
        r.unwrap_or_else(|e| std::panic::resume_unwind(e));
    });
}

// ------------------------------------------------- N08: names of the same file

#[test]
fn n08_every_name_in_the_trash_is_emptied() {
    for n in [2, 3] {
        let d = setup();
        let bin = bin_of(d.path());
        let outside = put(&d.path().join("outside"), "still needed");
        let twins: Vec<String> = (0..n).map(|k| format!("twin {k}")).collect();
        fs::create_dir_all(bin.join("files")).unwrap();
        for t in &twins {
            fs::hard_link(&outside, bin.join("files").join(t)).unwrap();
            record(&bin, t);
        }
        assert_eq!(fs::metadata(&outside).unwrap().nlink(), n + 1);
        let (items, errors) = trash::everything(std::slice::from_ref(&bin));
        assert!(errors.is_empty());
        assert_eq!(items.len() as u64, n, "every name counts");
        let o = go(Op::EmptyTrash { items, drives: vec![d.path().into()] });
        assert!(o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!((names(&bin.join("files")), names(&bin.join("info"))), (vec![], vec![]), "{n}");
        assert_eq!((text(&outside), fs::metadata(&outside).unwrap().nlink()), ("still needed".into(), 1));
    }
}

#[test]
fn n08_what_could_not_be_removed_is_said() {
    if rustix::process::geteuid().is_root() {
        return; // Nothing is forbidden to root.
    }
    let (d, bin) = drive_with(&["one"]);
    fs::hard_link(bin.join("files/one"), bin.join("files/two")).unwrap();
    record(&bin, "two");
    let rights = |m| fs::set_permissions(bin.join("files"), fs::Permissions::from_mode(m)).unwrap();
    rights(0o500);
    let o = empty(std::slice::from_ref(&bin), d.path());
    rights(0o700);
    assert_eq!(o.errors.len(), 2, "{:?}", o.errors);
    assert_eq!((names(&bin.join("files")).len(), names(&bin.join("info")).len()), (2, 2), "both are still complete");
}

// --------------------------------------------- N10: agreed to for another item

/// Take the item away and put another one there.
fn swap(p: &Path) {
    let away = p.with_file_name(format!("{} moved", p.file_name().unwrap().to_str().unwrap()));
    fs::rename(p, away).unwrap();
    put(p, "UNRELATED");
}

#[test]
fn n10_the_item_is_another_one_by_the_time_somebody_agrees() {
    for (moving, choice) in
        [(true, Choice::Replace), (true, Choice::KeepBoth), (false, Choice::Replace), (false, Choice::KeepBoth)]
    {
        let d = setup();
        let f = put(&d.path().join("from/a"), "SELECTED");
        let to = d.path().join("to");
        put(&to.join("a"), "existing");
        let (items, conflict, g) = (vec![f.clone()], Conflict::Ask, f.clone());
        let c = choice.clone();
        let asks = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let n = asks.clone();
        let op = if moving {
            Op::Move { items, to: to.clone(), conflict }
        } else {
            Op::Copy { items, to: to.clone(), conflict }
        };
        let o = asked(op, move |_| {
            if n.fetch_add(1, Relaxed) > 0 {
                return Reply::Cancel;
            }
            swap(&g);
            answer(c.clone())
        });
        let id = format!("moving: {moving}, {choice:?}");
        assert_eq!(text(&f), "UNRELATED", "{id}: something was taken that nobody had agreed to");
        assert_eq!((text(to.join("a")), names(&to)), ("existing".into(), vec!["a".into()]), "{id}");
        assert_eq!(text(d.path().join("from/a moved")), "SELECTED", "{id}");
        // Copying harms nothing, so the question comes again, about the new one.
        let told = if moving { !o.errors.is_empty() } else { asks.load(Relaxed) == 2 };
        assert!(told, "{id}: nobody was told: {:?}", o.errors);
    }
}

#[test]
fn n10_one_answer_for_all_is_for_those_that_were_there() {
    for choice in [Choice::Replace, Choice::KeepBoth] {
        let d = setup();
        let (from, to) = (d.path().join("from"), d.path().join("to"));
        for n in ["a", "b", "c"] {
            put(&from.join(n), "SELECTED");
            put(&to.join(n), "existing");
        }
        let items = ["a", "b", "c"].map(|n| from.join(n)).to_vec();
        let (dir, c) = (from.clone(), choice.clone());
        let mut n = 0;
        let o = asked(Op::Move { items, to: to.clone(), conflict: Conflict::Ask }, move |_| {
            n += 1;
            if n > 1 {
                return Reply::Cancel;
            }
            swap(&dir.join("b"));
            Reply::Clash { choice: c.clone(), all: true }
        });
        assert_eq!(text(from.join("b")), "UNRELATED", "{choice:?}");
        assert_eq!(text(to.join("b")), "existing", "{choice:?}");
        assert!(!all(&to).values().any(|x| x.3 == b"UNRELATED"), "{choice:?}");
        // The others are done as agreed.
        assert!(!from.join("a").exists() && !from.join("c").exists(), "{choice:?}");
        assert!(o.errors.iter().any(|e| e.0 == from.join("b")), "{choice:?}: {:?}", o.errors);
    }
}

#[test]
fn n10_a_folder_that_is_another_one_is_not_merged() {
    let d = setup();
    let (from, to) = (d.path().join("from/x"), d.path().join("to"));
    put(&from.join("a"), "SELECTED");
    put(&to.join("x/b"), "existing");
    let (dir, mut n) = (from.clone(), 0);
    let o = asked(Op::Move { items: vec![from.clone()], to: to.clone(), conflict: Conflict::Ask }, move |q| {
        let Question::Clash(_) = q else { panic!("{q:?}") };
        n += 1;
        if n > 1 {
            return Reply::Cancel;
        }
        fs::rename(&dir, dir.with_file_name("x moved")).unwrap();
        put(&dir.join("a"), "UNRELATED");
        put(&dir.join("private"), "UNRELATED too");
        answer(Choice::Merge)
    });
    assert_eq!((text(from.join("a")), text(from.join("private"))), ("UNRELATED".into(), "UNRELATED too".into()));
    assert_eq!(names(&to.join("x")), ["b"], "{:?}", o.errors);
    assert_eq!(text(d.path().join("from/x moved/a")), "SELECTED");
}

fn queue() -> (Jobs, std::sync::mpsc::Receiver<Event>) {
    let (tx, rx) = channel();
    let tx = std::sync::Mutex::new(tx);
    let tell = move |e| {
        let _ = tx.lock().unwrap().send(e);
    };
    (Jobs::new(tell), rx)
}

#[test]
fn n10_a_job_that_had_to_wait_takes_only_what_was_there() {
    for kind in ["move", "delete", "trash"] {
        let d = setup();
        let (from, to) = (d.path().join("from"), d.path().join("to"));
        let f = put(&from.join("a"), "SELECTED");
        fs::write(from.join("big"), vec![1u8; 40 << 20]).unwrap();
        fs::create_dir(&to).unwrap();
        fs::create_dir(d.path().join("far")).unwrap();
        let (mut jobs, rx) = queue();
        // The first one is stopped at once, and the second has to wait for it.
        let first = Op::Copy { items: vec![from.clone()], to: to.clone(), conflict: Conflict::KeepBoth };
        let first = jobs.add(first, "first".into(), String::new(), false);
        jobs.get(first).unwrap().progress.pause.store(true, Relaxed);
        let items = vec![f.clone()];
        let second = match kind {
            "move" => Op::Move { items, to: d.path().join("far"), conflict: Conflict::KeepBoth },
            "delete" => Op::Delete(items),
            _ => Op::Trash(items),
        };
        jobs.add(second, "second".into(), String::new(), false);
        assert!(matches!(jobs.state(1), platter::core::jobs::State::Queued(_)), "{kind}: it does not wait");
        // Time to look at what it is about.
        std::thread::sleep(Duration::from_millis(200));
        swap(&f);
        jobs.get(first).unwrap().progress.pause.store(false, Relaxed);
        let mut errors = Vec::new();
        while jobs.active() > 0 {
            if let Event::Ended(id) = rx.recv_timeout(Duration::from_secs(20)).expect("a job hangs") {
                let (_, o) = jobs.finish(id).unwrap();
                if id != first {
                    errors = o.errors;
                }
            }
        }
        assert_eq!(text(&f), "UNRELATED", "{kind}: {errors:?}");
        assert_eq!(text(from.join("a moved")), "SELECTED", "{kind}");
        assert!(!errors.is_empty(), "{kind}: nobody was told");
    }
}

#[test]
fn n10_trying_again_is_about_the_same_item() {
    if rustix::process::geteuid().is_root() {
        return; // Nothing is forbidden to root.
    }
    for kind in ["move", "delete", "trash"] {
        for swapped in [false, true] {
            let d = setup();
            let (from, to) = (d.path().join("from"), d.path().join("to"));
            let f = put(&from.join("a"), "SELECTED");
            fs::create_dir(&to).unwrap();
            let rights = |m| fs::set_permissions(&from, fs::Permissions::from_mode(m)).unwrap();
            rights(0o500);
            let items = vec![f.clone()];
            let o = go(match kind {
                "move" => Op::Move { items, to: to.clone(), conflict: Conflict::Ask },
                "delete" => Op::Delete(items),
                _ => Op::Trash(items),
            });
            rights(0o700);
            assert!(!o.errors.is_empty() && text(&f) == "SELECTED", "{kind}: {:?}", o.errors);
            let again = *o.again.unwrap_or_else(|| panic!("{kind}: can be tried again"));
            if swapped {
                swap(&f);
            }
            let o = go(again);
            if swapped {
                assert_eq!(text(&f), "UNRELATED", "{kind}");
                assert!(!o.errors.is_empty(), "{kind}: nobody was told");
                assert_eq!(names(&to), Vec::<String>::new(), "{kind}");
            } else {
                assert!(o.errors.is_empty() && !f.exists(), "{kind}: {:?}", o.errors);
            }
        }
    }
}

// ----------------------------------------------- N14: one file, several names

fn ino(p: impl AsRef<Path>) -> (u64, u64) {
    let m = fs::symlink_metadata(p).unwrap();
    (m.ino(), m.nlink())
}

/// `one`, `sub/two` and `sub/three` are the same file, `four` is just as long.
fn linked_tree(d: &Path) -> PathBuf {
    let t = d.join("tree");
    let one = put(&t.join("one"), "the same");
    fs::create_dir(t.join("sub")).unwrap();
    fs::hard_link(&one, t.join("sub/two")).unwrap();
    fs::hard_link(&one, t.join("sub/three")).unwrap();
    put(&t.join("four"), "the same");
    t
}

#[test]
fn n14_names_of_one_file_stay_names_of_one_file() {
    for moving in [false, true] {
        for near in [false, true] {
            let d = setup();
            let Some(far) = elsewhere(d.path()) else { return };
            let t = linked_tree(d.path());
            let to = if near { d.path().join("to") } else { far.path().to_path_buf() };
            fs::create_dir_all(&to).unwrap();
            let p = Progress::default();
            let (items, conflict) = (vec![t.clone()], Conflict::Ask);
            let op = if moving {
                Op::Move { items, to: to.clone(), conflict }
            } else {
                Op::Copy { items, to: to.clone(), conflict }
            };
            let o = platter::core::ops::run(op, &p, false);
            let id = format!("moving: {moving}, same drive: {near}");
            assert!(o.errors.is_empty(), "{id}: {:?}", o.errors);
            assert_eq!(t.exists(), !moving, "{id}");
            let n = to.join("tree");
            let (one, two, three, four) =
                (ino(n.join("one")), ino(n.join("sub/two")), ino(n.join("sub/three")), ino(n.join("four")));
            assert_eq!((one, two, three.1), (three, three, 3), "{id}");
            assert!(four.0 != one.0 && four.1 == 1, "{id}: another file that only looks the same");
            // An edit under one name is seen under all of them, and not in the
            // tree it came from.
            fs::File::options().append(true).open(n.join("sub/two")).unwrap().write_all(b" edited").unwrap();
            assert_eq!((text(n.join("one")), text(n.join("four"))), ("the same edited".into(), "the same".into()));
            if !moving {
                assert_eq!((text(t.join("one")), ino(t.join("one")).1), ("the same".into(), 3), "{id}");
            }
            assert!(p.done_bytes.load(Relaxed) <= p.total_bytes.load(Relaxed), "{id}: the bar goes past its end");
        }
    }
}

/// A name outside of what is copied stays with the original.
#[test]
fn n14_a_name_elsewhere_is_not_followed() {
    let d = setup();
    let Some(far) = elsewhere(d.path()) else { return };
    let t = linked_tree(d.path());
    let outside = d.path().join("outside");
    fs::hard_link(t.join("one"), &outside).unwrap();
    let o = mv(&[&t], far.path(), Conflict::Ask);
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    assert_eq!((text(&outside), ino(&outside).1), ("the same".into(), 1));
    assert_eq!(ino(far.path().join("tree/one")).1, 3);
    fs::write(&outside, "changed").unwrap();
    assert_eq!(text(far.path().join("tree/sub/two")), "the same");
}

#[test]
fn n14_with_conflicts_nothing_that_was_there_gets_linked() {
    let d = setup();
    let Some(far) = elsewhere(d.path()) else { return };
    let t = linked_tree(d.path());
    // One of the names is taken there, by a file with a second name of its own.
    let taken = put(&far.path().join("tree/sub/two"), "there before");
    fs::hard_link(&taken, far.path().join("tree/theirs")).unwrap();
    let o = copy(&[&t], far.path(), Conflict::Merge);
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    let n = far.path().join("tree");
    assert_eq!((text(n.join("sub/two")), ino(n.join("sub/two"))), ("there before".into(), ino(n.join("theirs"))));
    assert_eq!(ino(&taken).1, 2);
    // Both are kept, and every name of ours has the right contents.
    assert_eq!(text(n.join("sub/two_2")), "the same", "{:?}", names(&n.join("sub")));
    fs::write(n.join("one"), "edited").unwrap();
    assert_eq!((text(&taken), text(t.join("one"))), ("there before".into(), "the same".into()));
}

#[test]
fn n14_cancelling_leaves_no_name_behind() {
    in_time(|| {
        let d = setup();
        let Some(far) = elsewhere(d.path()) else { return Some(()) };
        let t = linked_tree(d.path());
        fs::write(t.join("zz big"), noise(32 << 20)).unwrap();
        fs::hard_link(t.join("zz big"), t.join("zz big too")).unwrap();
        let before = all(&t);
        let p = Progress::default();
        let op = Op::Move { items: vec![t.clone()], to: far.path().into(), conflict: Conflict::Ask };
        let o = while_paused(op, &p, bytes(4 << 20), || p.cancel.store(true, Relaxed))?;
        assert!(o.cancelled && o.errors.is_empty(), "{:?}", o.errors);
        assert_eq!(names(far.path()), Vec::<String>::new());
        assert_eq!((all(&t), ino(t.join("one")).1), (before, 3));
        Some(())
    });
}

/// The copy of the first name is changed by somebody else before the second one
/// comes. Then the second is a copy of its own, with the right contents.
#[test]
fn n14_a_changed_copy_gets_no_second_name() {
    in_time(|| {
        let d = setup();
        let Some(far) = elsewhere(d.path()) else { return Some(()) };
        let t = d.path().join("tree");
        // One name is copied before the large file, and the other one after it.
        let order = in_order(&t, &["1", "2", "3"]);
        let one = put(&order[0].join("one"), "the same");
        fs::write(order[1].join("big"), noise(32 << 20)).unwrap();
        fs::hard_link(&one, order[2].join("two")).unwrap();
        let inside = |k: usize, n: &str| Path::new(order[k].file_name().unwrap()).join(n);
        let op = Op::Copy { items: vec![t.clone()], to: far.path().into(), conflict: Conflict::Ask };
        let o = while_paused(op, &Progress::default(), bytes(4 << 20), || {
            let part = part_in(far.path());
            assert!(!part.join(inside(2, "two")).exists());
            fs::write(part.join(inside(0, "one")), "CHANGED!").unwrap();
        })?;
        let n = far.path().join("tree");
        assert_eq!(text(n.join(inside(0, "one"))), "CHANGED!");
        assert_eq!(text(n.join(inside(2, "two"))), "the same");
        assert_eq!(o.errors.len(), 1, "{:?}", o.errors);
        assert_eq!(o.errors[0].0, one, "it is said which one that is");
        assert_eq!(text(one), "the same");
        Some(())
    });
}
