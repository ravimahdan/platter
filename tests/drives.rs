//! Drives with file systems other than the usual one, such as FAT on a stick.
//! These only run where `PLATTER_DRIVES` names folders on such drives, with `:`
//! between them, as `scripts/test-drives.sh` makes them in a virtual machine.
//! There, the system also forgets all the time what it knows about files, so
//! that those without fixed numbers get new ones.

mod common;

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::*;
use platter::core::archive::{Format, Level, pack::Making};
use platter::core::identity::Seen;
use platter::core::ops::{self, Conflict, Op, Progress};
use platter::core::{trash, unfinished};

/// A new folder on each of the drives, together with the sort of drive.
fn drives() -> Vec<(String, tempfile::TempDir)> {
    let Some(all) = std::env::var_os("PLATTER_DRIVES") else { return Vec::new() };
    let mounts = fs::read_to_string("/proc/mounts").unwrap();
    std::env::split_paths(&all)
        .map(|d| {
            let line = mounts.lines().find(|l| l.split(' ').nth(1) == d.to_str()).expect("a drive of its own");
            (line.split(' ').nth(2).unwrap().into(), tempfile::tempdir_in(&d).unwrap())
        })
        .collect()
}

/// Bytes that no two files share.
fn noise(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    std::iter::repeat_with(|| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 32) as u8
    })
    .take(n)
    .collect()
}

fn file(p: &Path, seed: u64, n: usize) -> PathBuf {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, noise(seed, n)).unwrap();
    p.into()
}

/// Folders and files as they are there now, read from the drive.
fn content(d: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    fn go(d: &Path, top: &Path, out: &mut BTreeMap<String, Option<Vec<u8>>>) {
        for e in fs::read_dir(d).unwrap().map(|e| e.unwrap()) {
            let name = e.path().strip_prefix(top).unwrap().to_string_lossy().into_owned();
            if e.file_type().unwrap().is_dir() {
                out.insert(name, None);
                go(&e.path(), top, out);
            } else {
                out.insert(name, Some(fs::read(e.path()).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    go(d, d, &mut out);
    out
}

fn tree(d: &Path) -> PathBuf {
    let t = d.join("tree");
    let long = "ö".repeat(100);
    for (i, (n, size)) in [
        ("empty", 0),
        ("small.txt", 10),
        ("block", 4096),
        ("large.bin", 3_000_001),
        ("sub/one", 70_000),
        ("sub/deeper/two", 1_000_000),
        ("sub/deeper/.hidden", 5),
        ("Grüße & 日本.txt", 77),
        (long.as_str(), 9),
    ]
    .into_iter()
    .enumerate()
    {
        file(&t.join(n), i as u64 + 1, size);
    }
    fs::create_dir(t.join("nothing in it")).unwrap();
    // Nearly all of it is a gap.
    let f = File::create(t.join("gap")).unwrap();
    f.set_len(9 << 20).unwrap();
    drop(f);
    t
}

fn fine(what: &str, o: &ops::Outcome) {
    assert!(o.errors.is_empty() && !o.cancelled, "{what}: {:?}", o.errors);
}

fn each(f: impl Fn(&str, &Path, &Path)) {
    for (kind, d) in drives() {
        let here = setup();
        println!("  {kind}");
        f(&kind, d.path(), here.path());
        no_leftovers(d.path());
        no_leftovers(here.path());
    }
}

#[test]
fn copying_and_moving_there_and_back() {
    each(|kind, there, here| {
        let t = tree(here);
        let all = content(&t);
        fine(kind, &copy(&[&t], there, Conflict::Ask));
        assert_eq!(content(&there.join("tree")), all, "{kind}: copied there");
        let back = here.join("back");
        fs::create_dir(&back).unwrap();
        fine(kind, &copy(&[&there.join("tree")], &back, Conflict::Ask));
        assert_eq!(content(&back.join("tree")), all, "{kind}: copied back");
        fs::remove_dir_all(there.join("tree")).unwrap();

        let o = mv(&[&t], there, Conflict::Ask);
        fine(kind, &o);
        assert!(!t.exists());
        assert_eq!(content(&there.join("tree")), all, "{kind}: moved there");
        fine(kind, &undo(o));
        assert!(!there.join("tree").exists());
        assert_eq!(content(&t), all, "{kind}: taken back");
        fine(kind, &mv(&[&t], there, Conflict::Ask));
        // From long ago, unlike everything else here. FAT gives a file the date of
        // today when it goes, which is no change to what is in it.
        for n in ["small.txt", "large.bin", "sub/one"] {
            let f = File::options().write(true).open(there.join("tree").join(n)).unwrap();
            f.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_600_000_000)).unwrap();
        }
        fs::remove_dir_all(&back).unwrap();
        fs::create_dir(&back).unwrap();
        fine(kind, &mv(&[&there.join("tree")], &back, Conflict::Ask));
        assert!(!there.join("tree").exists());
        assert_eq!(content(&back.join("tree")), all, "{kind}: moved back");
    });
}

#[test]
fn replacing_merging_and_the_trash() {
    each(|kind, d, _| {
        let (from, to) = (d.join("from"), d.join("to"));
        file(&from.join("a"), 1, 5000);
        file(&to.join("a"), 2, 6000);
        file(&from.join("dir/new"), 3, 10);
        file(&to.join("dir/old"), 4, 10);
        let before = content(d);
        // The old ones go to the Trash of the drive, and come back.
        let o = mv(&[&from.join("a"), &from.join("dir")], &to, Conflict::Replace);
        fine(kind, &o);
        assert_eq!(
            content(&to),
            BTreeMap::from([
                ("a".into(), Some(noise(1, 5000))),
                ("dir".into(), None),
                ("dir/new".into(), Some(noise(3, 10))),
            ])
        );
        fine(kind, &undo(o));
        assert_eq!(content(d), before, "{kind}: replaced and taken back");
        let o = mv(&[&from.join("dir")], &to, Conflict::Merge);
        fine(kind, &o);
        assert!(!from.join("dir").exists() && to.join("dir/new").exists() && to.join("dir/old").exists());
        fine(kind, &undo(o));
        assert_eq!(content(d), before, "{kind}: merged and taken back");
        let o = copy(&[&from.join("a")], &to, Conflict::KeepBoth);
        fine(kind, &o);
        assert_eq!(names(&to).len(), 3);
        fine(kind, &undo(o));
        assert_eq!(content(d), before, "{kind}: both kept and taken back");

        let o = go(Op::Trash(vec![to.clone(), from.join("a")]));
        fine(kind, &o);
        assert!(!to.exists() && !from.join("a").exists());
        fine(kind, &undo(o));
        assert_eq!(content(d), before, "{kind}: back from the Trash");
    });
}

/// What was agreed to is deleted, also if it has another number by now. What is
/// something else by now is not.
#[test]
fn deleting_what_was_shown() {
    each(|kind, d, _| {
        file(&d.join("dir/inner/x"), 1, 100);
        file(&d.join("dir/y"), 2, 100_000);
        file(&d.join("f"), 3, 10);
        file(&d.join("stays"), 4, 10);
        file(&d.join("other"), 5, 10);
        let see = |n: &str| Seen::at(d.join(n)).unwrap();
        let seen = vec![see("dir"), see("f"), see("other")];
        // Long enough to be forgotten, and for the clock of FAT.
        std::thread::sleep(Duration::from_millis(300));
        fs::remove_file(d.join("other")).unwrap();
        file(&d.join("other"), 6, 20);
        let o = go(Op::DeleteThese(seen));
        assert_eq!(o.errors.len(), 1, "{kind}: {:?}", o.errors);
        assert_eq!(o.errors[0].0, d.join("other"));
        assert_eq!(names(d), ["other", "stays"], "{kind}");
        assert_eq!(fs::read(d.join("other")).unwrap(), noise(6, 20));

        // And the Trash of the drive.
        let o = go(Op::Trash(vec![d.join("other"), d.join("stays")]));
        fine(kind, &o);
        let bin = o.undo.unwrap().trashed[0].now.ancestors().nth(2).unwrap().to_path_buf();
        let top = bin.parent().unwrap().to_path_buf();
        if !bin.starts_with(trash::home_trash()) {
            // Not the Trash of the home folder, which other tests are using.
            let mut bins = trash::all_trashes([top.clone()].into_iter());
            bins.retain(|b| *b != trash::home_trash());
            let (items, errors) = trash::everything(&bins);
            assert!(errors.is_empty() && items.len() >= 2, "{kind}: {errors:?} {items:?}");
            std::thread::sleep(Duration::from_millis(300));
            fine(kind, &go(Op::EmptyTrash { items, drives: vec![top] }));
            assert!(names(&bin.join("files")).is_empty() && names(&bin.join("info")).is_empty(), "{kind}");
        }
    });
}

#[test]
fn renaming_many_at_once() {
    each(|kind, d, _| {
        for (i, n) in ["a", "b", "c", "Case.txt"].into_iter().enumerate() {
            file(&d.join(n), i as u64, 100);
        }
        let before = content(d);
        let p = |n: &str| d.join(n);
        let o = go(Op::Rename(vec![
            (p("a"), "b".into()),
            (p("b"), "a".into()),
            (p("c"), "d".into()),
            (p("Case.txt"), "case.TXT".into()),
        ]));
        fine(kind, &o);
        assert_eq!(names(d), ["a", "b", "case.TXT", "d"], "{kind}");
        assert_eq!(fs::read(p("a")).unwrap(), noise(1, 100));
        assert_eq!(fs::read(p("b")).unwrap(), noise(0, 100));
        fine(kind, &undo(o));
        assert_eq!(content(d), before, "{kind}");
        // Only the case, one item: some drives take it for the same name.
        let u = ops::rename(&p("a"), "A").unwrap();
        assert_eq!(names(d), ["A", "Case.txt", "b", "c"], "{kind}");
        fine(kind, &go(Op::Undo(u)));
        assert_eq!(content(d), before, "{kind}");
        file(&d.join("Folder/in it"), 9, 10);
        let u = ops::rename(&p("Folder"), "folder").unwrap();
        assert_eq!(names(d), ["Case.txt", "a", "b", "c", "folder"], "{kind}");
        fine(kind, &go(Op::Undo(u)));
        assert_eq!(names(d), ["Case.txt", "Folder", "a", "b", "c"], "{kind}");
        fs::remove_dir_all(p("Folder")).unwrap();
        // A name that is taken, whatever its case is.
        let taken = if p("CASE.TXT").exists() { "CASE.TXT" } else { "Case.txt" };
        assert!(ops::rename(&p("b"), taken).is_err(), "{kind}");
        assert_eq!(content(d), before, "{kind}");
    });
}

/// What a drive cannot hold is said, and the original stays.
#[test]
fn what_a_drive_cannot_hold() {
    each(|kind, there, here| {
        let foreign = matches!(kind, "vfat" | "exfat" | "ntfs3");
        let from = here.join("from");
        file(&from.join("what: is \"this\"?"), 1, 10);
        file(&from.join("good"), 2, 10);
        let o = mv(&[&from], there, Conflict::Ask);
        if foreign && !o.errors.is_empty() {
            assert!(from.join("what: is \"this\"?").exists(), "{kind}: {:?}", o.errors);
        } else {
            fine(kind, &o);
            assert!(there.join("from/what: is \"this\"?").exists());
        }
        let total =
            ["good", "what: is \"this\"?"].map(|n| from.join(n).exists() || there.join("from").join(n).exists());
        assert_eq!(total, [true, true], "{kind}: nothing is gone");
        println!("    odd name: {:?}", o.errors.iter().map(|e| &e.1).collect::<Vec<_>>());
        // More than 4 GB in one file, all of it a gap.
        let big = here.join("big");
        File::create(&big).unwrap().set_len((4 << 30) + 5).unwrap();
        let o = mv(&[&big], there, Conflict::Ask);
        println!("    large file: {:?}", o.errors.iter().map(|e| &e.1).collect::<Vec<_>>());
        if o.errors.is_empty() {
            assert_eq!(there.join("big").metadata().unwrap().len(), (4 << 30) + 5);
            fs::remove_file(there.join("big")).unwrap();
        } else {
            assert!(big.exists() && !there.join("big").exists(), "{kind}");
        }
        // Links and rights.
        std::os::unix::fs::symlink("good", here.join("link")).unwrap();
        let o = mv(&[&here.join("link")], there, Conflict::Ask);
        println!("    link: {:?}", o.errors.iter().map(|e| &e.1).collect::<Vec<_>>());
        let link = |d: &Path| d.join("link").symlink_metadata().is_ok();
        assert!(link(here) != link(there) && link(here) != o.errors.is_empty(), "{kind}");
    });
}

#[test]
fn archives_there() {
    each(|kind, there, here| {
        let t = tree(here);
        let all = content(&t);
        for (format, name) in [(Format::Zip, "x.zip"), (Format::TarGz, "x.tar.gz"), (Format::SevenZ, "x.7z")] {
            let to = there.join(name);
            let m = Making { items: vec![t.clone()], to: to.clone(), format, level: Level::Normal, password: None };
            fine(kind, &go(Op::Pack(m)));
            fine(kind, &go(Op::Unpack { items: vec![to.clone()], to: there.into(), own_folder: true }));
            assert_eq!(content(&there.join("x/tree")), all, "{kind} {name}");
            fs::remove_dir_all(there.join("x")).unwrap();
            fs::remove_file(to).unwrap();
        }
    });
}

/// More than fits: said before, or when it is full. Nothing half done stays.
#[test]
fn a_drive_that_is_too_small() {
    each(|kind, there, here| {
        let s = rustix::fs::statvfs(there).unwrap();
        let free = s.f_bavail * s.f_frsize;
        if free > 700 << 20 {
            println!("    left out: it is too large to be filled");
            return;
        }
        file(&there.join("filler"), 1, (free - (6 << 20)) as usize);
        let many = here.join("many");
        for i in 0..12 {
            file(&many.join(format!("f{i}")), i, 1 << 20);
        }
        let all = content(&many);
        let o = mv(&[&many], there, Conflict::Ask);
        assert!(!o.errors.is_empty(), "{kind}: it cannot have worked");
        println!("    {}", o.errors[0].1);
        // Each file is whole at one of the two places.
        for (n, b) in all {
            let at = [many.join(&n), there.join("many").join(&n)].into_iter().find(|p| p.exists());
            assert_eq!(fs::read(at.unwrap_or_else(|| panic!("{kind}: {n} is gone"))).ok(), b, "{kind}: {n}");
        }
    });
}

/// Pulled out in the middle of the work. `PLATTER_PULL` is a file: once it is
/// there, somebody takes away the drive that `PLATTER_STICK` is on.
#[test]
fn pulled_out() {
    let (Some(stick), Some(pull)) = (std::env::var_os("PLATTER_STICK"), std::env::var_os("PLATTER_PULL")) else {
        return;
    };
    let (stick, here) = (PathBuf::from(stick), setup());
    let from = here.path().join("from");
    for i in 0..60 {
        file(&from.join(format!("f{i}")), i, 2 << 20);
    }
    let all = content(&from);
    let progress = std::sync::Arc::new(Progress::default());
    let p = progress.clone();
    std::thread::spawn(move || {
        if reached(&p, bytes(20 << 20)) {
            fs::write(pull, "").unwrap();
        }
    });
    let start = Instant::now();
    let op = Op::Move { items: vec![from.clone()], to: stick.clone(), conflict: Conflict::Ask };
    let o = ops::run(op, &progress, true);
    let done = progress.done_bytes.load(std::sync::atomic::Ordering::Relaxed) >> 20;
    println!("    pulled out after {done} MB and {:?}: {:?}", start.elapsed(), o.errors.first().map(|e| &e.1));
    assert!(done >= 20, "not in the middle of the work");
    assert!(!o.errors.is_empty(), "it was pulled out, and nobody noticed");
    // The drive is gone, so everything has to be here still.
    assert_eq!(content(&from), all);
}

/// On a stick that is slower than the computer, the bar must not be full long
/// before the copy is: whoever believes it pulls the stick out too early.
#[test]
fn the_bar_goes_with_a_slow_stick() {
    let Some(stick) = std::env::var_os("PLATTER_SLOW") else { return };
    let here = setup();
    let from = file(&here.path().join("large"), 1, 120 << 20);
    let progress = std::sync::Arc::new(Progress::default());
    let (p, over) = (progress.clone(), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let (o, start) = (over.clone(), Instant::now());
    let look = std::thread::spawn(move || {
        use std::sync::atomic::Ordering::Relaxed;
        let (mut half, mut full) = (None, None);
        while !o.load(Relaxed) {
            let done = p.done_bytes.load(Relaxed) >> 20;
            half = half.or((done >= 60).then(|| start.elapsed()));
            full = full.or((done >= 120).then(|| start.elapsed()));
            std::thread::sleep(Duration::from_millis(5));
        }
        (half.unwrap(), full)
    });
    let op = Op::Copy { items: vec![from], to: PathBuf::from(&stick), conflict: Conflict::Ask };
    let r = ops::run(op, &progress, true);
    let all = start.elapsed();
    over.store(true, std::sync::atomic::Ordering::Relaxed);
    let (half, full) = look.join().unwrap();
    // Not seen: it was full only when all was done.
    let full = full.unwrap_or(all);
    println!("    half after {half:?}, full after {full:?}, done after {all:?}");
    assert!(r.errors.is_empty(), "{:?}", r.errors);
    assert!(all > Duration::from_secs(3), "the stick is not slow");
    assert!(full > all / 2 && half > all / 5, "the bar was ahead of the drive");
}

/// The first half of a test of a power cut. It moves files for ever, and says
/// after each what is done. Whoever runs it turns the machine off meanwhile.
/// `PLATTER_POWER` is `cut:HERE:THERE`, or `look:HERE:THERE` after that.
#[test]
fn power_cut() {
    let Some(what) = std::env::var("PLATTER_POWER").ok() else { return };
    let mut w = what.split(':');
    let (what, here, there) = (w.next().unwrap(), Path::new(w.next().unwrap()), Path::new(w.next().unwrap()));
    // Notes about unfinished work have to be on a drive as well.
    setup();
    // SAFETY: this test runs alone.
    unsafe { std::env::set_var("XDG_STATE_HOME", here.join("state")) };
    let (from, size) = (here.join("from"), |i: u64| (i as usize * 7919) % 900_000);
    const N: u64 = 400;
    match what {
        "cut" => {
            for i in 0..N {
                file(&from.join(format!("{i:03}")), i, size(i));
            }
            rustix::fs::syncfs(File::open(here).unwrap()).unwrap();
            println!("READY");
            // The worst case: that the originals are gone is on the drive at
            // once, and the copies only if the app made sure of it.
            let h = File::open(here).unwrap();
            std::thread::spawn(move || {
                loop {
                    rustix::fs::syncfs(&h).unwrap();
                }
            });
            for i in 0..N {
                let o = mv(&[&from.join(format!("{i:03}"))], there, Conflict::Ask);
                fine("moving", &o);
                println!("DONE {i}");
                std::io::stdout().flush().unwrap();
            }
            println!("ALL DONE");
        }
        "look" => {
            let t = unfinished::tidy();
            println!("tidied: {} removed", t.removed);
            let done: u64 = std::env::var("PLATTER_DONE").unwrap().parse().unwrap();
            let (mut moved, mut stayed) = (0, 0);
            for i in 0..N {
                let n = format!("{i:03}");
                let good = |d: &Path| {
                    let mut b = Vec::new();
                    let Ok(mut f) = File::open(d.join(&n)) else { return None };
                    f.read_to_end(&mut b).unwrap();
                    Some(b == noise(i, size(i)))
                };
                match (good(&from), good(there)) {
                    (None, Some(true)) => moved += 1,
                    (a, b) if i <= done && b != Some(true) => panic!("{n} was moved, but: here {a:?}, there {b:?}"),
                    (Some(true), None) => stayed += 1,
                    // Copied, and the original was still to be removed.
                    (Some(true), Some(true)) => println!("both: {n}"),
                    (Some(true), Some(false)) => println!("a bad copy, but the original is there: {n}"),
                    (a, b) => panic!("LOST {n}: here {a:?}, there {b:?}"),
                }
            }
            no_leftovers(there);
            println!("LOOKED: {moved} moved, {stayed} not yet");
        }
        _ => panic!("cut or look"),
    }
}
