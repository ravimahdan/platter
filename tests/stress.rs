//! Large amounts, for minutes on end. Not part of the usual run; use
//! `scripts/test-stress.sh`, which also limits the memory. Every test looks
//! first whether there is far more room than it needs.
//!
//! Lines beginning with `STRESS` are what was measured.

mod common;
#[path = "common/win.rs"]
mod win;

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use eframe::egui::{Event, Key};

use common::*;
use platter::core::archive::pack::Making;
use platter::core::archive::{Format, Level};
use platter::core::ops::{self, Conflict, Op, Progress, Question, Reply};
use platter::core::{listing, scan, search};
use win::{CTRL, NONE, Win};

const GB: u64 = 1 << 30;

/// How many files; `PLATTER_STRESS` changes it.
fn many() -> usize {
    std::env::var("PLATTER_STRESS").ok().and_then(|v| v.parse().ok()).unwrap_or(10_000).clamp(100, 100_000)
}

fn room(d: &Path, need: u64) {
    let s = rustix::fs::statvfs(d).unwrap();
    let free = s.f_bavail * s.f_frsize;
    assert!(free > need * 4, "not enough free space to be sure: {free} bytes");
}

/// Memory of this process in MB: now, and the most there ever was.
fn memory() -> (u64, u64) {
    let s = fs::read_to_string("/proc/self/status").unwrap();
    let get = |k: &str| {
        s.lines().find_map(|l| l.strip_prefix(k)?.trim().strip_suffix(" kB")?.trim().parse::<u64>().ok()).unwrap_or(0)
    };
    (get("VmRSS:") / 1024, get("VmHWM:") / 1024)
}
fn open_files() -> usize {
    fs::read_dir("/proc/self/fd").unwrap().count()
}

fn timed<T>(what: &str, n: usize, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    println!("STRESS | {what} | {n} | {:.0} ms | {} MB |", t.elapsed().as_secs_f64() * 1000.0, memory().0);
    r
}

fn good(o: &ops::Outcome) {
    assert!(o.errors.is_empty() && !o.cancelled, "{:?}", &o.errors[..o.errors.len().min(3)]);
}

/// `n` small files, all in one folder.
fn plant(d: &Path, n: usize) -> PathBuf {
    let d = d.join("many");
    fs::create_dir(&d).unwrap();
    for i in 0..n {
        fs::write(d.join(format!("file number {i}.txt")), i.to_string()).unwrap();
    }
    d
}

#[test]
#[ignore = "large, see scripts/test-stress.sh"]
fn one_folder_with_many_files() {
    let (t, n) = (setup(), many());
    room(t.path(), GB);
    let d = plant(t.path(), n);
    let l = timed("read a folder", n, || listing::list(&d, |_| {}));
    assert_eq!(l.entries.len(), n);
    for k in [listing::SortKey::Name, listing::SortKey::Size, listing::SortKey::Modified] {
        let rows = timed(&format!("sort by {}", k.id()), n, || listing::arrange(&l, k, false, true, "", &|_| None));
        assert_eq!(rows.len(), n);
    }
    let found = AtomicUsize::new(0);
    timed("search", n, || {
        search::search(t.path(), "number 7", true, false, &search::Progress::default(), &|b| {
            found.fetch_add(b.entries.len(), Relaxed);
        })
    });
    assert!(found.load(Relaxed) > n / 20);
    let s = timed("measure", n, || scan::scan(&d, false, &scan::Progress::default())).unwrap();
    assert_eq!(s.files, n as u64);

    let to = t.path().join("to");
    fs::create_dir(&to).unwrap();
    good(&timed("copy", n, || copy(&[&d], &to, Conflict::Ask)));
    assert_eq!(fs::read_dir(to.join("many")).unwrap().count(), n);
    // The same again on top of it: every single one is in the way.
    let o = timed("copy again, skip all", n, || copy(&[&d], &to, Conflict::Skip));
    assert!(o.errors.is_empty());
    let away = t.path().join("away");
    fs::create_dir(&away).unwrap();
    good(&timed("move on the same drive", n, || mv(&[&to.join("many")], &away, Conflict::Ask)));
    let all: Vec<PathBuf> = fs::read_dir(away.join("many")).unwrap().map(|e| e.unwrap().path()).collect();
    let o = timed("to the Trash, one by one", n, || go(Op::Trash(all)));
    good(&o);
    assert_eq!(fs::read_dir(away.join("many")).unwrap().count(), 0);
    good(&timed("undo", n, || undo(o)));
    assert_eq!(fs::read_dir(away.join("many")).unwrap().count(), n);
    good(&timed("delete", n, || go(Op::Delete(vec![away.join("many")]))));
    assert!(!away.join("many").exists());
    assert_eq!(fs::read_dir(&d).unwrap().count(), n, "the originals");
    no_leftovers(t.path());
}

#[test]
#[ignore = "large, see scripts/test-stress.sh"]
fn renaming_and_packing_many() {
    let (t, n) = (setup(), many().min(20_000));
    room(t.path(), GB);
    let d = plant(t.path(), n);
    let list = (0..n).map(|i| (d.join(format!("file number {i}.txt")), format!("{i:06}.txt"))).collect();
    let o = timed("rename many", n, || go(Op::Rename(list)));
    good(&o);
    assert!(d.join("000007.txt").exists());
    good(&timed("undo renaming", n, || undo(o)));
    if let Some(other) = elsewhere(t.path()) {
        // Fewer, as each waits for the drive on its way back.
        let few = n.min(2_000);
        let all: Vec<PathBuf> = (0..few).map(|i| d.join(format!("file number {i}.txt"))).collect();
        let op = Op::Move { items: all, to: other.path().into(), conflict: Conflict::Ask };
        let o = timed("move to another drive, one by one", few, || go(op));
        good(&o);
        assert_eq!(fs::read_dir(&d).unwrap().count(), n - few);
        assert_eq!(fs::read_dir(other.path()).unwrap().count(), few);
        good(&timed("undo", few, || undo(o)));
        assert_eq!(fs::read_dir(&d).unwrap().count(), n);
    }
    for f in [Format::Zip, Format::TarZst, Format::SevenZ] {
        let a = t.path().join(format!("a{}", f.ending()));
        let m = Making { items: vec![d.clone()], to: a.clone(), format: f, level: Level::Fast, password: None };
        good(&timed(&format!("compress to {}", f.ending()), n, || go(Op::Pack(m))));
        let to = t.path().join(format!("out{}", f.ending()));
        fs::create_dir(&to).unwrap();
        let op = Op::Unpack { items: vec![a], to: to.clone(), own_folder: false };
        good(&timed(&format!("extract {}", f.ending()), n, || asked(op, no_questions)));
        assert_eq!(fs::read_dir(to.join("many")).unwrap().count(), n);
    }
    no_leftovers(t.path());
}

/// The window with all of them in it. No frame may take so long that it looks
/// frozen.
#[test]
#[ignore = "large, see scripts/test-stress.sh"]
fn the_window_with_many_files() {
    let (t, n) = (setup(), many());
    room(t.path(), GB);
    let d = plant(t.path(), n);
    let mut w = Win::open(Some(t.path()));
    w.click("many");
    w.key(NONE, Key::Enter);
    timed("show them in the window", n, || w.until("the list", |w| w.sees("file number 0.txt")));
    let mut slowest = (Duration::ZERO, "");
    let mut act = |w: &mut Win, what: &'static str, f: &mut dyn FnMut(&mut Win)| {
        let start = Instant::now();
        f(w);
        let mut each = start.elapsed();
        for _ in 0..20 {
            let t = Instant::now();
            w.steps(1);
            each = each.max(t.elapsed());
        }
        println!("STRESS | window: {what} | {n} | {:.0} ms | {} MB |", each.as_secs_f64() * 1000.0, memory().0);
        slowest = slowest.max((each, what));
    };
    act(&mut w, "go to the end", &mut |w| w.key(NONE, Key::End));
    act(&mut w, "go to the beginning", &mut |w| w.key(NONE, Key::Home));
    act(&mut w, "select all", &mut |w| w.key(CTRL, Key::A));
    act(&mut w, "copy", &mut |w| w.event(Event::Copy));
    act(&mut w, "sort by size", &mut |w| w.click_part("Sort by Size"));
    act(&mut w, "as icons", &mut |w| w.key(CTRL, Key::Num2));
    act(&mut w, "in columns", &mut |w| w.key(CTRL, Key::Num3));
    act(&mut w, "as a list", &mut |w| w.key(CTRL, Key::Num1));
    act(&mut w, "filter", &mut |w| w.write("number 99"));
    act(&mut w, "no filter", &mut |w| w.key(NONE, Key::Escape));
    // Files come and go while it is looked at.
    for i in 0..500 {
        fs::write(d.join(format!("new {i}")), "").unwrap();
        fs::remove_file(d.join(format!("file number {i}.txt"))).unwrap();
        if i % 50 == 0 {
            act(&mut w, "files change", &mut |w| w.steps(1));
        }
    }
    w.until("the new ones", |w| !w.sees("file number 0.txt"));
    println!(
        "STRESS | window: slowest step ({}) | {n} | {:.0} ms | {} MB |",
        slowest.1,
        slowest.0.as_secs_f64() * 1e3,
        memory().1
    );
    // Without optimisation it takes several times as long.
    let most = if cfg!(debug_assertions) { 4000 } else { 1000 };
    assert!(slowest.0 < Duration::from_millis(most), "{slowest:?}");
}

/// The same work again and again must not make it grow.
#[test]
#[ignore = "large, see scripts/test-stress.sh"]
fn hundreds_of_rounds_do_not_add_up() {
    let t = setup();
    let d = t.path().join("s");
    for i in 0..40 {
        put(&d.join(format!("{}/{i}.txt", i % 4)), &"x".repeat(2000));
    }
    let to = t.path().join("to");
    fs::create_dir(&to).unwrap();
    let round = || {
        let o = copy(&[&d], &to, Conflict::Ask);
        good(&o);
        good(&undo(o));
        let a = to.join("a.zip");
        let m =
            Making { items: vec![d.clone()], to: a.clone(), format: Format::Zip, level: Level::Fast, password: None };
        good(&go(Op::Pack(m)));
        good(&asked(Op::Unpack { items: vec![a.clone()], to: to.clone(), own_folder: true }, no_questions));
        good(&go(Op::Delete(fs::read_dir(&to).unwrap().map(|e| e.unwrap().path()).collect())));
    };
    for _ in 0..20 {
        round();
    }
    let (before, files) = (memory().0, open_files());
    timed("rounds of copy, undo, compress, extract, delete", 300, || (0..300).for_each(|_| round()));
    let (after, files_after) = (memory().0, open_files());
    assert!(names(&to).is_empty());
    assert!(files_after <= files + 2, "open files: {files}, then {files_after}");
    assert!(after < before + 60, "memory: {before} MB, then {after} MB");

    // The window: tabs, folders, searches.
    let mut w = Win::open(Some(t.path()));
    let mut use_it = |n: usize| {
        for i in 0..n {
            w.key(CTRL, Key::T);
            w.visit(&d.join((i % 4).to_string()));
            w.key(CTRL, [Key::Num1, Key::Num2, Key::Num3][i % 3]);
            w.write("1");
            w.key(NONE, Key::Escape);
            w.key(NONE, Key::F5);
            w.key(CTRL, Key::W);
        }
        w.steps(30);
    };
    use_it(30);
    let (before, files) = (memory().0, open_files());
    timed("rounds in the window", 400, || use_it(400));
    let (after, files_after) = (memory().0, open_files());
    println!("STRESS | open files, before and after | 400 | {files} and {files_after} | {before} then {after} MB |");
    assert!(files_after <= files + 8, "open files: {files}, then {files_after}");
    assert!(after < before + 80, "memory: {before} MB, then {after} MB");
}

/// 60 GB of zeros in a few megabytes. It asks before it writes more than one
/// of them, and leaves nothing when the answer is no.
#[test]
#[ignore = "large, see scripts/test-stress.sh"]
fn an_archive_bomb() {
    let t = setup();
    room(t.path(), 2 * GB);
    let a = t.path().join("bomb.tar.zst");
    let size = 60 * GB;
    {
        let mut h = tar::Header::new_gnu();
        h.set_size(size);
        h.set_mode(0o644);
        h.set_cksum();
        let mut z = zstd::Encoder::new(fs::File::create(&a).unwrap(), 1).unwrap();
        z.multithread(4).unwrap();
        tar::Builder::new(&mut z).append_data(&mut h, "zeros", std::io::repeat(0).take(size)).unwrap();
        z.finish().unwrap().flush().unwrap();
    }
    let packed = fs::metadata(&a).unwrap().len();
    assert!(packed < 20 << 20, "{packed}");
    let to = t.path().join("to");
    fs::create_dir(&to).unwrap();
    let p = Progress::default();
    *p.answers.lock().unwrap() = Some(Box::new(|q| {
        let Question::Huge { unpacked, .. } = q else { panic!("{q:?}") };
        assert!(*unpacked < 2 * GB, "asks too late: {unpacked}");
        Reply::Cancel
    }));
    let op = Op::Unpack { items: vec![a], to: to.clone(), own_folder: true };
    let o = timed("an archive bomb is stopped", 1, || ops::run(op, &p, false));
    assert!(o.cancelled);
    assert!(names(&to).is_empty(), "{:?}", names(&to));
}
