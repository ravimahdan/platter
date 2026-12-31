//! What happens when the system says no, or the app is killed, at a certain
//! step. `strace` makes single calls fail in a process of its own. Without it,
//! or where it is not allowed, these tests say so and do nothing.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use platter::core::ops::{self, Choice, Conflict, Op, Outcome, Progress, Question, Reply};
use platter::core::{files, trash, unfinished};

mod common;
use common::*;

/// The part that runs under `strace`. Does nothing when run like the others.
#[test]
fn worker() {
    let Some(job) = std::env::var("PLATTER_TEST_JOB").ok() else { return };
    // What new files are not to have, if it says so.
    let job = match job.split_once(" with umask ") {
        None => job,
        Some((job, mask)) => {
            rustix::process::umask(rustix::fs::Mode::from_raw_mode(u32::from_str_radix(mask, 8).unwrap()));
            job.to_string()
        }
    };
    let d = PathBuf::from(std::env::var_os("PLATTER_TEST_DIR").unwrap());
    let far = std::env::var_os("PLATTER_TEST_FAR").map(PathBuf::from).unwrap_or_default();
    let p = |n: &str| d.join(n);
    let run = |op: Op| {
        let progress = Progress::default();
        *progress.answers.lock().unwrap() = Some(Box::new(|q| match q {
            Question::Clash(_) => Reply::Clash { choice: Choice::Replace, all: false },
            _ => Reply::Cancel,
        }));
        ops::run(op, &progress, true)
    };
    let named = |r: Result<ops::Undo, String>| match r {
        Ok(_) => Outcome::default(),
        Err(e) => Outcome::failed(Path::new("name"), e),
    };
    println!("ready");
    std::io::stdout().flush().unwrap();
    let o = match &*job {
        "delete" => run(Op::Delete(vec![p("from/x")])),
        "delete two" => run(Op::Delete(vec![p("from/w"), p("from/x")])),
        "two" => run(Op::Rename(vec![(p("a"), "x".into()), (p("b"), "y".into())])),
        "far copy" => run(Op::Copy { items: vec![p("from/x")], to: far.clone(), conflict: Conflict::Ask }),
        "rename" => named(ops::rename(&p("a"), "b")),
        "swap" => run(Op::Rename(vec![(p("a"), "b".into()), (p("b"), "a".into())])),
        "circle" => run(Op::Rename(vec![(p("a"), "b".into()), (p("b"), "c".into()), (p("c"), "a".into())])),
        "undo swap" => {
            let o = run(Op::Rename(vec![(p("a"), "b".into()), (p("b"), "a".into())]));
            run(Op::Undo(o.undo.unwrap()))
        }
        "move" => run(Op::Move { items: vec![p("from/x")], to: p("to"), conflict: Conflict::Ask }),
        "merge" => run(Op::Move { items: vec![p("from/x")], to: p("to"), conflict: Conflict::Merge }),
        "far" => run(Op::Move { items: vec![p("from/x")], to: far.clone(), conflict: Conflict::Ask }),
        // Stopped when all is copied and the original is compared with it.
        "far stopped" => {
            let progress = Progress::default();
            std::thread::scope(|s| {
                s.spawn(|| {
                    while !matches!(progress.phase(), ops::Phase::Checking | ops::Phase::Done) {
                        std::hint::spin_loop();
                    }
                    progress.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                });
                ops::run(
                    Op::Move { items: vec![p("from/x")], to: far.clone(), conflict: Conflict::Ask },
                    &progress,
                    true,
                )
            })
        }
        "copy near" => run(Op::Copy { items: vec![p("from/x")], to: p("to"), conflict: Conflict::Ask }),
        "unpack" => run(Op::Unpack { items: vec![p("x.zip")], to: p("to"), own_folder: true }),
        "trash" => run(Op::Trash(vec![p("from/x")])),
        "restore" => {
            let files = trash::home_trash().join("files");
            let items = fs::read_dir(files).unwrap().map(|e| e.unwrap().path()).collect();
            run(Op::Restore { items, conflict: Conflict::Ask })
        }
        "save" => match files::write(&p("a"), b"new") {
            Ok(()) => Outcome::default(),
            Err(e) => Outcome::failed(&p("a"), e.to_string()),
        },
        "clean" => {
            let t = unfinished::tidy();
            println!("tidied {} {:?} {:?}", t.removed, t.renamed, t.renamed_else);
            Outcome::default()
        }
        j => panic!("{j}"),
    };
    for (p, e) in &o.errors {
        println!("error {} | {}", p.display(), e.replace('\n', " "));
    }
    println!("again {}", o.again.is_some());
    println!("apart {}", o.apart);
    println!("end");
}

struct Bench {
    d: tempfile::TempDir,
    far: Option<Far>,
}

struct Said {
    errors: Vec<String>,
    all: String,
    /// It got to the end and was not killed.
    end: bool,
}

impl Bench {
    /// A place with its own Trash and notes, so that tests do not tidy up after
    /// one another. `None` if calls cannot be made to fail here.
    fn new() -> Option<Self> {
        let d = setup();
        let ok = Command::new("strace").args(["-qq", "-o", "/dev/null", "true"]).status().is_ok_and(|s| s.success());
        if !ok {
            eprintln!("skipped: strace is missing or not allowed here");
            return None;
        }
        let far = elsewhere(d.path());
        Some(Self { d, far })
    }

    fn p(&self, n: &str) -> PathBuf {
        self.d.path().join(n)
    }

    fn start(&self, job: &str, faults: &[&str]) -> std::process::Child {
        let mut c = Command::new("strace");
        c.args(["-f", "-qq", "-o", "/dev/null"]);
        for f in faults {
            c.arg("-e").arg(format!("inject={f}"));
        }
        if faults.is_empty() {
            c.args(["-e", "trace=none"]);
        }
        c.arg(std::env::current_exe().unwrap())
            .args(["worker", "--exact", "--nocapture", "--test-threads=1"])
            .env("PLATTER_TEST_JOB", job)
            .env("PLATTER_TEST_DIR", self.d.path())
            .env("PLATTER_TEST_FAR", self.far.as_ref().map_or(Path::new(""), |f| f.path()))
            .env("HOME", self.p("home"))
            .env("XDG_DATA_HOME", self.p("data"))
            .env("XDG_STATE_HOME", self.p("state"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c.spawn().unwrap()
    }

    fn run(&self, job: &str, faults: &[&str]) -> Said {
        self.run_while(job, faults, || ())
    }

    /// `f` runs as soon as the job has begun.
    fn run_while(&self, job: &str, faults: &[&str], f: impl FnOnce()) -> Said {
        let mut c = self.start(job, faults);
        let mut out = BufReader::new(c.stdout.take().unwrap());
        let mut all = String::new();
        while !all.contains("ready") && out.read_line(&mut all).unwrap() > 0 {}
        f();
        for l in out.lines().map_while(Result::ok) {
            all += &(l + "\n");
        }
        c.wait().unwrap();
        let errors = all.lines().filter_map(|l| l.strip_prefix("error ").map(String::from)).collect();
        Said { errors, end: all.lines().any(|l| l == "end"), all }
    }

    fn trashed(&self) -> Vec<String> {
        let f = self.p("data/Trash/files");
        if f.is_dir() { names(&f) } else { Vec::new() }
    }
}

const NO_FLAG: &str = "renameat2:error=EINVAL";

// ------------------------------------------------- B10: drives without the flag

/// Everything that is not a hidden folder of the tests.
fn seen(d: &Path) -> Vec<String> {
    names(d).into_iter().filter(|n| !["state", "data", "home"].contains(&&**n)).collect()
}

#[test]
fn b10_without_the_flag_nothing_is_replaced_either() {
    // They mostly wait, so all at the same time.
    std::thread::scope(|s| {
        // How much a drive has: second names for files, or not even that.
        for links in [true, false] {
            for what in ["file", "link", "folder", "full folder"] {
                // When somebody else makes something there: never, or while the
                // first, second or third call is on its way.
                for race in [None, Some(120), Some(370), Some(620)] {
                    s.spawn(move || without_the_flag(links, what, race));
                }
            }
        }
    });
}

fn without_the_flag(links: bool, what: &str, race: Option<u64>) {
    let Some(b) = Bench::new() else { return };
    match what {
        "file" => drop(put(&b.p("a"), "mine")),
        "link" => symlink("mine", b.p("a")).unwrap(),
        "folder" => fs::create_dir(b.p("a")).unwrap(),
        _ => drop(put(&b.p("a/in"), "mine")),
    }
    // Time for somebody else, before each step there is.
    let slow = if race.is_some() { ":delay_enter=250000" } else { "" };
    let mut faults = vec![format!("{NO_FLAG}{slow}")];
    if !links {
        faults.push(format!("linkat:error=EPERM{slow}"));
    }
    if race.is_some() {
        faults.push(format!("rename,mkdir,mkdirat{}{slow}", if links { ",linkat" } else { "" }));
    }
    let faults: Vec<&str> = faults.iter().map(|f| &**f).collect();
    let id = format!("{what}, links: {links}, race: {race:?}");
    let mut theirs = false;
    let r = b.run_while("rename", &faults, || {
        if let Some(t) = race {
            std::thread::sleep(Duration::from_millis(t));
            let f = fs::File::create_new(b.p("b"));
            theirs = f.is_ok_and(|mut f| f.write_all(b"UNRELATED").is_ok());
        }
    });
    assert!(r.end, "{id}: {}", r.all);
    let at = |n: &str| match what {
        "file" => fs::read_to_string(b.p(n)).is_ok_and(|t| t == "mine"),
        "link" => fs::read_link(b.p(n)).is_ok_and(|l| l == Path::new("mine")),
        "folder" => names(&b.p(n)).is_empty(),
        _ => text(b.p(n).join("in")) == "mine",
    };
    if theirs {
        let now = fs::read_to_string(b.p("b")).ok();
        assert_eq!(now.as_deref(), Some("UNRELATED"), "{id}: replaced");
        assert!(at("a"), "{id}");
        assert!(r.errors.len() == 1 && r.errors[0].contains("already exists"), "{id}: {:?}", r.errors);
    } else {
        assert!(r.errors.is_empty(), "{id}: {:?}", r.errors);
        assert_eq!(seen(b.d.path()), ["b"], "{id}");
        assert!(at("b"), "{id}");
    }
}

#[test]
fn b10_the_trash_and_moving_work_without_the_flag() {
    // The last one is a drive that nothing is known about, which can only copy.
    for more in [&[][..], &["linkat:error=EPERM", "statfs:error=ENOSYS"][..]] {
        let faults: Vec<&str> = [&[NO_FLAG], more].concat();
        let Some(b) = Bench::new() else { return };
        put(&b.p("from/x/deep/file"), "1");
        let file = put(&b.p("from/x/f"), "2");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o751)).unwrap();
        fs::create_dir(b.p("to")).unwrap();
        let before = fs::metadata(&file).unwrap();
        for job in ["trash", "restore", "move"] {
            let r = b.run(job, &faults);
            assert!(r.end && r.errors.is_empty(), "{job}, {more:?}: {}", r.all);
        }
        assert_eq!((text(b.p("to/x/deep/file")), text(b.p("to/x/f"))), ("1".into(), "2".into()));
        let after = fs::metadata(b.p("to/x/f")).unwrap();
        assert_eq!((after.mode(), after.mtime_nsec()), (before.mode(), before.mtime_nsec()));
        put(&b.p("a"), "a");
        put(&b.p("b"), "b");
        put(&b.p("c"), "c");
        let r = b.run("circle", &faults);
        assert!(r.errors.is_empty(), "{more:?}: {:?}", r.errors);
        assert_eq!(["a", "b", "c"].map(|n| text(b.p(n))), ["c", "a", "b"]);
        let r = b.run("undo swap", &faults);
        assert!(r.errors.is_empty(), "{more:?}: {:?}", r.errors);
        assert_eq!(["a", "b", "c"].map(|n| text(b.p(n))), ["c", "a", "b"]);
    }
}

/// The same drive, and the power fails after any of the names has gone.
#[test]
fn b10_swapping_by_copying_when_it_is_cut_short() {
    let faults = [NO_FLAG, "linkat:error=EPERM", "statfs:error=ENOSYS"];
    for when in 1..=4 {
        let Some(b) = Bench::new() else { return };
        for x in ["a", "b"] {
            put(&b.p(x), x);
        }
        let mut all = faults.to_vec();
        let kill = format!("unlink,unlinkat:signal=SIGKILL:when={when}");
        all.push(&kill);
        b.run("swap", &all);
        let c = b.run("clean", &faults);
        let now: Vec<String> = seen(b.d.path()).iter().filter(|n| !n.starts_with('.')).map(|n| text(b.p(n))).collect();
        for x in ["a", "b"] {
            assert!(now.iter().any(|n| n == x), "killed at {when}: {x} is lost from view: {now:?} {}", c.all);
        }
    }
}

// --------------------------------------------------- B12, B13, B14: errors said

#[test]
fn b12_a_write_error_after_unpacking_is_said() {
    let Some(b) = Bench::new() else { return };
    let a = put(&b.p("s/a"), "1");
    let zip = b.p("x.zip");
    use platter::core::archive::{Format, Level, pack::Making};
    let m = Making { items: vec![a], to: zip.clone(), format: Format::Zip, level: Level::Fast, password: None };
    assert!(go(Op::Pack(m)).errors.is_empty());
    fs::create_dir(b.p("to")).unwrap();
    let r = b.run("unpack", &["syncfs:error=EIO"]);
    assert!(r.end && r.errors.len() == 1 && r.errors[0].contains("write error"), "{}", r.all);
    // What there is may still be good, and says so to nobody but the user.
    assert_eq!(text(b.p("to/x/a")), "1");
    assert!(zip.exists());
    let r = b.run("unpack", &[]);
    assert!(r.errors.is_empty(), "{}", r.all);
}

#[test]
fn b13_a_folder_that_cannot_be_removed_after_merging() {
    let Some(b) = Bench::new() else { return };
    put(&b.p("from/x/a"), "1");
    put(&b.p("to/x/b"), "2");
    let r = b.run("merge", &["rmdir,unlinkat:error=EIO"]);
    assert!(r.end && r.errors.len() == 1, "{}", r.all);
    assert!(r.errors[0].starts_with(b.p("from/x").to_str().unwrap()) && r.all.contains("again true"), "{}", r.all);
    assert_eq!((names(&b.p("to/x")), names(&b.p("from/x"))), (vec!["a".into(), "b".into()], vec![]));
}

#[test]
fn b14_rights_and_dates_that_could_not_be_written() {
    for (call, folder) in [("fchmod", false), ("fchmod", true), ("utimensat", false), ("utimensat", true)] {
        let Some(b) = Bench::new() else { return };
        let Some(far) = &b.far else { return };
        let f = put(&b.p(if folder { "from/x/a" } else { "from/x" }), "1");
        fs::set_permissions(&f, fs::Permissions::from_mode(0o751)).unwrap();
        for (errno, moved) in [("EIO", false), ("EROFS", false), ("EOPNOTSUPP", true)] {
            let r = b.run("far", &[&format!("{call}:error={errno}")]);
            let id = format!("{call} {errno}, folder: {folder}");
            assert!(r.end, "{id}: {}", r.all);
            assert_eq!(f.exists(), !moved, "{id}: {}", r.all);
            // A drive that has no such thing is no reason to complain.
            assert_eq!(r.errors.is_empty(), moved, "{id}: {:?}", r.errors);
            if !moved {
                assert_eq!(fs::metadata(&f).unwrap().mode() & 0o777, 0o751);
                assert!(!b.trashed().iter().any(|t| t == "x"), "{id}");
            }
            for n in names(far.path()) {
                let p = far.path().join(n);
                if p.is_dir() { fs::remove_dir_all(p).unwrap() } else { fs::remove_file(p).unwrap() }
            }
        }
    }
}

/// Everything about moving to another drive that can go wrong at the very end.
#[test]
fn b03_a_move_that_fails_at_the_end_keeps_the_original() {
    for fault in ["syncfs:error=EIO", "renameat2:error=EIO", "unlinkat:error=EIO", "copy_file_range:error=EIO"] {
        let Some(b) = Bench::new() else { return };
        let Some(far) = &b.far else { return };
        put(&b.p("from/x/a"), "1");
        put(&b.p("from/x/s/b"), "2");
        let r = b.run("far", &[fault]);
        assert!(r.end && !r.errors.is_empty(), "{fault}: {}", r.all);
        assert_eq!((text(b.p("from/x/a")), text(b.p("from/x/s/b"))), ("1".into(), "2".into()), "{fault}");
        if fault.starts_with("syncfs") || fault.starts_with("unlinkat") {
            assert_eq!(text(far.path().join("x/s/b")), "2", "{fault}");
        }
        if fault.starts_with("renameat2") {
            no_leftovers(far.path());
        }
        // Without the fault it works, whatever was left the first time.
        let r = b.run("far", &[]);
        assert!(r.errors.is_empty() && !b.p("from/x").exists(), "{fault}: {}", r.all);
        assert_eq!((text(far.path().join("x/a")), text(far.path().join("x/s/b"))), ("1".into(), "2".into()));
    }
}

// ------------------------------------------- N05: the moment an original goes

/// All files below a folder with what is in them.
fn texts(d: &Path) -> Vec<(String, String)> {
    let mut v = Vec::new();
    for n in names(d) {
        let p = d.join(&n);
        if p.is_dir() {
            v.extend(texts(&p).into_iter().map(|(m, t)| (format!("{n}/{m}"), t)));
        } else {
            v.push((n, fs::read_to_string(p).unwrap_or_default()));
        }
    }
    v
}

fn until(what: &str, f: impl Fn() -> bool) {
    let start = std::time::Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(20), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The original has a hidden name by now, or goes as it is in a moment.
fn about_to_go(b: &Bench) {
    let start = std::time::Instant::now();
    while b.p("from/x").exists() && start.elapsed() < Duration::from_millis(250) {
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Everything that is removed takes a while to go, and that is when somebody
/// else puts something in its place.
#[test]
fn n05_what_comes_to_the_place_of_something_that_goes_stays() {
    std::thread::scope(|s| {
        for job in ["delete", "far"] {
            // Before each call that takes away a name, and before and after the
            // one that puts the item aside.
            for (k, slow) in [
                "unlink,unlinkat:delay_enter=600000",
                "renameat2:delay_enter=600000",
                "renameat2:delay_exit=600000",
                "unlink,unlinkat:delay_exit=600000",
            ]
            .into_iter()
            .enumerate()
            {
                s.spawn(move || {
                    let Some(b) = Bench::new() else { return };
                    let Some(far) = &b.far else { return };
                    let f = put(&b.p("from/x"), "ORIGINAL");
                    let r = b.run_while(job, &[slow], || {
                        if job == "far" {
                            until("the copy", || far.path().join("x").exists());
                        }
                        if k != 1 {
                            about_to_go(&b);
                        } else {
                            std::thread::sleep(Duration::from_millis(150));
                        }
                        // As programs save: the old one goes, a new one comes.
                        if f.exists() {
                            fs::rename(&f, b.p("from/kept")).unwrap();
                        }
                        fs::write(&f, "UNRELATED").unwrap();
                    });
                    let id = format!("{job}, {slow}");
                    let (here, there) = (texts(&b.p("from")), texts(far.path()));
                    assert!(r.end, "{id}: {}", r.all);
                    let at = |t: &str| here.iter().chain(&there).any(|x| x.1 == t && !x.0.contains(".platter-"));
                    assert_eq!(text(&f), "UNRELATED", "{id}: {here:?} {}", r.all);
                    assert!(job == "delete" || at("ORIGINAL"), "{id}: {here:?} {there:?}");
                    no_leftovers(&b.p("from"));
                    no_leftovers(far.path());
                });
            }
        }
    });
}

/// A server knows no way to keep others from writing. What somebody writes into
/// the copy after it was compared is noticed all the same, even if size and date
/// are what they were.
#[test]
fn k44_a_copy_on_a_server_that_is_changed_after_it_was_compared() {
    // Of the drive nothing is known then, and nothing can be held.
    const SERVER: [&str; 2] = ["statfs:error=ENOSYS", "fcntl:error=EINVAL"];
    std::thread::scope(|s| {
        for folder in [false, true] {
            for touched in [true, false] {
                s.spawn(move || {
                    let Some(b) = Bench::new() else { return };
                    let Some(far) = &b.far else { return };
                    let item = if folder { "x/in" } else { "x" };
                    let (from, copy) = (put(&b.p("from").join(item), "ORIGINAL"), far.path().join(item));
                    let faults = [&SERVER[..], &["unlink,unlinkat:delay_enter=500000:when=1"]].concat();
                    let r = b.run_while("far", &faults, || {
                        until("it steps aside", || copy.exists() && !from.exists());
                        std::thread::sleep(Duration::from_millis(150));
                        if touched {
                            let was = fs::metadata(&copy).unwrap().modified().unwrap();
                            fs::write(&copy, "CHANGED!").unwrap();
                            fs::File::options().write(true).open(&copy).unwrap().set_modified(was).unwrap();
                        }
                    });
                    let id = format!("folder: {folder}, touched: {touched}: {}", r.all);
                    assert!(r.end, "{id}");
                    assert_eq!(r.errors.is_empty(), !touched, "{id}");
                    assert_eq!(from.exists(), touched, "{id}: the only good version is gone");
                    assert_eq!(text(&copy), if touched { "CHANGED!" } else { "ORIGINAL" }, "{id}");
                    assert!(!touched || text(&from) == "ORIGINAL", "{id}");
                    no_leftovers(&b.p("from"));
                });
            }
        }
    });
}

/// Other programs go on working in a folder while it is deleted for good. They
/// have it open, so its hidden name does not keep them out. What they do there by
/// then was not there when somebody agreed to the rest.
#[test]
fn k40_what_comes_into_a_folder_that_goes_stays() {
    std::thread::scope(|s| {
        for how in
            ["a file", "a file from elsewhere", "a second name", "a folder", "a folder from elsewhere", "an edit"]
        {
            for job in ["delete", "delete two"] {
                s.spawn(move || {
                    let Some(b) = Bench::new() else { return };
                    let x = b.p("from/x");
                    // Read in this order. The first one takes a while to go.
                    for n in ["1", "2", "3"] {
                        put(&x.join(n).join("old"), "ORIGINAL");
                        put(&x.join(n).join("sub/old"), "ORIGINAL");
                    }
                    let last = fs::read_dir(&x).unwrap().last().unwrap().unwrap().file_name();
                    // From before all of this, also by its dates.
                    put(&b.p("their/thing"), "UNRELATED");
                    put(&b.p("their/dir/thing"), "UNRELATED");
                    put(&b.p("from/w/old"), "ORIGINAL");
                    std::thread::sleep(Duration::from_millis(30));
                    let inside = fs::File::open(x.join(&last)).unwrap();
                    let r = b.run_while(job, &["unlink,unlinkat:delay_enter=150000"], || {
                        // With two of them, the first one is still on its way.
                        until("it goes", || !if job == "delete" { x.exists() } else { b.p("from/w").exists() });
                        let d = PathBuf::from(format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&inside)));
                        match how {
                            "a file" => fs::write(d.join("new"), "UNRELATED").unwrap(),
                            "a file from elsewhere" => fs::rename(b.p("their/thing"), d.join("new")).unwrap(),
                            "a second name" => fs::hard_link(b.p("their/thing"), d.join("new")).unwrap(),
                            "a folder" => {
                                fs::create_dir(d.join("new")).unwrap();
                                fs::write(d.join("new/thing"), "UNRELATED").unwrap();
                            }
                            "a folder from elsewhere" => fs::rename(b.p("their/dir"), d.join("new")).unwrap(),
                            "an edit" => fs::write(d.join("sub/old"), "UNRELATED").unwrap(),
                            how => panic!("{how}"),
                        }
                    });
                    let id = format!("{how}, {job}: {}", r.all);
                    assert!(r.end, "{id}");
                    let mut here = texts(&b.p("from"));
                    here.retain(|t| t.0 != "w/old");
                    assert_eq!(b.p("from/w").exists(), job == "delete", "{id}");
                    // Only that, at its place, under the old name of the folder.
                    let kept: Vec<_> = here.iter().filter(|t| t.1 == "UNRELATED").collect();
                    assert_eq!(kept.len(), 1, "{id}: lost: {here:?}");
                    assert!(kept[0].0.starts_with(&format!("x/{}/", last.to_str().unwrap())), "{id}: {here:?}");
                    assert_eq!(here.len(), 1, "{id}: more than that was kept: {here:?}");
                    assert!(r.errors.iter().any(|e| e.contains("while")), "{id}: not said why");
                    no_leftovers(&b.p("from"));
                });
            }
        }
    });
}

/// What Platter does to the dates itself is no reason to keep anything.
#[test]
fn k40_what_nobody_touches_goes_completely() {
    let d = setup();
    let p = |n: &str| d.path().join(n);
    // Second names inside one folder, in two of them, and beside them.
    let one = put(&p("x/a/one"), "1");
    for n in ["x/two", "x/a/three", "y/four", "stays"] {
        fs::create_dir_all(p(n).parent().unwrap()).unwrap();
        fs::hard_link(&one, p(n)).unwrap();
    }
    put(&p("z/in/deep/file"), "1");
    put(&p("z/in/other"), "1");
    // The last ones are inside each other, as in a list of what was found. And
    // all of it is as new as can be.
    let all = ["x", "y", "z/in/deep/file", "z/in/deep", "z/in", "z"];
    let o = go(Op::Delete(all.iter().map(|n| p(n)).collect()));
    assert!(o.errors.is_empty(), "{:?}", o.errors);
    assert_eq!(names(d.path()), ["stays"]);
}

/// It has stepped aside, and then it cannot be removed, or not all of it. What
/// is left gets its name back, or the next one that is free, and that is said.
#[test]
fn n05_what_could_not_be_removed_gets_its_name_back() {
    const NO_LINKS: &str = "link,linkat:error=EPERM";
    std::thread::scope(|s| {
        for drive in [&[][..], &[NO_FLAG], &[NO_FLAG, NO_LINKS]] {
            for folder in [false, true] {
                for taken in [false, true] {
                    s.spawn(move || {
                        let Some(b) = Bench::new() else { return };
                        let x = b.p("from/x");
                        if folder {
                            put(&x.join("in/a"), "ORIGINAL");
                            put(&x.join("in/b"), "ORIGINAL");
                        } else {
                            put(&x, "ORIGINAL");
                        }
                        put(&b.p("from/other"), "OTHER");
                        let faults = [drive, &["unlink,unlinkat:error=EIO:delay_enter=400000:when=1"]].concat();
                        let r = b.run_while("delete", &faults, || {
                            if taken {
                                until("it steps aside", || !x.exists());
                                fs::write(&x, "UNRELATED").unwrap();
                            }
                        });
                        let (id, here) = (format!("{drive:?} {folder} {taken}: {}", r.all), texts(&b.p("from")));
                        assert!(r.end && !r.errors.is_empty(), "{id}");
                        let of = |t: &str| here.iter().filter(|h| h.1 == t).map(|h| &*h.0).collect::<Vec<_>>();
                        let left = of("ORIGINAL");
                        assert_eq!((of("OTHER"), left.len()), (vec!["other"], 1), "{id} {here:?}");
                        let called = left[0].split('/').next().unwrap();
                        assert_eq!(called, if taken { "x_2" } else { "x" }, "{id} {here:?}");
                        assert_eq!(of("UNRELATED"), if taken { vec!["x"] } else { vec![] }, "{id}");
                        assert_eq!(r.errors.iter().any(|e| e.contains("“x_2”")), taken, "{id}");
                        no_leftovers(&b.p("from"));
                        // Its note could not be removed at first either. That does no harm.
                        let r = b.run("clean", &[]);
                        assert_eq!(texts(&b.p("from")), here, "{id} {}", r.all);
                        assert_eq!(names(&b.p("state/platter/unfinished")), Vec::<String>::new(), "{id}");
                    });
                }
            }
        }
        // Not even that works. It says so, and the next start does it.
        s.spawn(|| {
            let Some(b) = Bench::new() else { return };
            put(&b.p("from/x"), "ORIGINAL");
            let r = b.run("delete", &["unlink,unlinkat:error=EIO:when=1", "renameat2:error=EIO:when=2+"]);
            assert!(r.end && r.errors.iter().any(|e| e.contains(".platter-")), "{}", r.all);
            assert!(!b.p("from/x").exists() && names(&b.p("from")).len() == 1);
            let r = b.run("clean", &[]);
            assert_eq!(texts(&b.p("from")), [("x".into(), "ORIGINAL".into())], "{}", r.all);
            assert_eq!(names(&b.p("state/platter/unfinished")), Vec::<String>::new());
        });
    });
}

/// The copy or the original is written to at the very end of a move. One good
/// version of the original is there afterwards, and what was written as well.
#[test]
fn n05_what_is_written_at_the_last_moment_is_not_lost() {
    std::thread::scope(|s| {
        for target in ["the copy", "the original"] {
            for slow in [
                "unlink,unlinkat:delay_enter=600000",
                "renameat2:delay_exit=600000",
                "unlink,unlinkat:delay_exit=600000",
            ] {
                for by in ["writing", "replacing"] {
                    s.spawn(move || {
                        let Some(b) = Bench::new() else { return };
                        let Some(far) = &b.far else { return };
                        let f = put(&b.p("from/x"), "ORIGINAL");
                        let copy = far.path().join("x");
                        // Through a file that is open already, as an editor has it.
                        let old = fs::File::open(&f).unwrap();
                        let r = b.run_while("far", &[slow], || {
                            until("the copy", || copy.exists());
                            about_to_go(&b);
                            let it = if target == "the copy" {
                                copy.clone()
                            } else {
                                PathBuf::from(format!("/proc/self/fd/{}", std::os::fd::AsRawFd::as_raw_fd(&old)))
                            };
                            if by == "writing" {
                                // Waits until Platter lets go of it, if it holds it.
                                let mut w = fs::File::options().write(true).open(it).unwrap();
                                w.write_all(b"CHANGED!").unwrap();
                            } else if target == "the copy" {
                                fs::write(far.path().join("new"), "CHANGED!").unwrap();
                                fs::rename(far.path().join("new"), &copy).unwrap();
                            } else if !f.exists() {
                                fs::write(b.p("from/new"), "CHANGED!").unwrap();
                                fs::rename(b.p("from/new"), &f).unwrap();
                            }
                        });
                        let id = format!("{by} {target}, {slow}");
                        assert!(r.end, "{id}: {}", r.all);
                        let (here, there) = (texts(&b.p("from")), texts(far.path()));
                        let at = |t: &str| here.iter().chain(&there).any(|x| x.1 == t && !x.0.contains(".platter-"));
                        assert!(at("ORIGINAL"), "{id}: {here:?} {there:?} {}", r.all);
                        let hidden = here.iter().chain(&there).any(|x| x.0.contains(".platter-"));
                        assert!(!hidden, "{id}: {here:?} {there:?} {}", r.all);
                        if target == "the copy" {
                            assert!(at("CHANGED!"), "{id}: {here:?} {there:?} {}", r.all);
                            // Written long after all was over changes nothing. If it
                            // was in time, it is said and the original is back.
                            if f.exists() {
                                assert!(!r.errors.is_empty(), "{id}: nobody was told");
                            }
                        }
                    });
                }
            }
        }
    });
}

/// Killed at each step while an original goes. It is there after the next start,
/// or there is a whole copy.
#[test]
fn n05_killed_while_an_original_goes() {
    std::thread::scope(|s| {
        for job in ["delete", "far"] {
            for call in ["unlink,unlinkat", "renameat2"] {
                for when in 1..=3 {
                    s.spawn(move || {
                        let Some(b) = Bench::new() else { return };
                        let Some(far) = &b.far else { return };
                        put(&b.p("from/x"), "ORIGINAL");
                        put(&b.p("from/other"), "UNRELATED");
                        let r = b.run(job, &[&format!("{call}:signal=SIGKILL:when={when}")]);
                        let c = b.run("clean", &[]);
                        let id = format!("{job}, killed at {call} {when}: {}{}", r.all, c.all);
                        let (here, there) = (texts(&b.p("from")), texts(far.path()));
                        assert!(here.contains(&("other".into(), "UNRELATED".into())), "{id}");
                        no_leftovers(&b.p("from"));
                        no_leftovers(far.path());
                        let whole = |v: &[(String, String)]| v.contains(&("x".into(), "ORIGINAL".into()));
                        if job == "far" {
                            assert!(whole(&here) || whole(&there), "{id}: {here:?} {there:?}");
                        }
                        // Nothing in between: it is there, or it is gone.
                        assert!(here.iter().chain(&there).all(|x| ["ORIGINAL", "UNRELATED"].contains(&&*x.1)), "{id}");
                    });
                }
            }
        }
    });
}

/// Killed at each step while a copy goes again because the move was stopped. The
/// original is whole, and after the next start nothing half done is left.
#[test]
fn k50_killed_while_a_copy_is_taken_back() {
    for folder in [false, true] {
        std::thread::scope(|s| {
            for (call, when) in
                ["unlink,unlinkat", "renameat2", "pwrite64"].iter().flat_map(|c| (1..=6).map(move |w| (c, w)))
            {
                s.spawn(move || {
                    let Some(b) = Bench::new() else { return };
                    let Some(far) = &b.far else { return };
                    let x = b.p("from/x");
                    let all = if folder { vec![x.join("a"), x.join("s/b")] } else { vec![x.clone()] };
                    let size = 300 << 20;
                    for f in &all {
                        put(f, "ORIGINAL");
                        fs::File::options().write(true).open(f).unwrap().set_len(size).unwrap();
                    }
                    let r = b.run("far stopped", &[&format!("{call}:signal=SIGKILL:when={when}")]);
                    let c = b.run("clean", &[]);
                    let id = format!("folder {folder}, killed at {call} {when}: {}{}", r.all, c.all);
                    let whole = |f: &Path| {
                        let mut b = [0; 8];
                        let r = fs::File::open(f).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b));
                        r.is_ok() && &b == b"ORIGINAL" && fs::metadata(f).unwrap().len() == size
                    };
                    // Unless the move was done before it could be stopped.
                    let there = far.path().join("x");
                    let copies: Vec<PathBuf> =
                        if folder { vec![there.join("a"), there.join("s/b")] } else { vec![there.clone()] };
                    assert!(all.iter().zip(&copies).all(|(a, c)| whole(a) || whole(c)), "{id}");
                    if there.exists() {
                        assert!(copies.iter().all(|c| whole(c)), "{id}: half of it is left");
                    }
                    let hidden = |d: &Path| names(d).iter().any(|n| n.contains(".platter"));
                    assert!(!hidden(far.path()) && !hidden(&b.p("from")), "{id}: {:?}", names(far.path()));
                    assert!(names(far.path()).iter().all(|n| n == "x"), "{id}: {:?}", names(far.path()));
                });
            }
        });
    }
}

/// Killed between making something hidden and writing down that it is there.
#[test]
fn k41_killed_right_after_something_was_made() {
    std::thread::scope(|s| {
        for (job, when) in ["far copy", "copy near"].iter().flat_map(|j| (1..=5).map(move |w| (j, w))) {
            for folder in [false, true] {
                s.spawn(move || {
                    let Some(b) = Bench::new() else { return };
                    let Some(far) = &b.far else { return };
                    put(&b.p(if folder { "from/x/a" } else { "from/x" }), "ORIGINAL");
                    fs::create_dir_all(b.p("to")).unwrap();
                    let r = b.run(job, &[&format!("pwrite64:signal=SIGKILL:when={when}")]);
                    let c = b.run("clean", &[]);
                    let id = format!("{job}, {folder}, {when}: {}{}", r.all, c.all);
                    for to in [far.path().to_path_buf(), b.p("to")] {
                        no_leftovers(&to);
                        assert!(names(&to).iter().all(|n| n == "x"), "{id}: {:?}", names(&to));
                    }
                });
            }
        }
    });
}

// ------------------------- N06, N09: drives where a name can only be copied

/// Neither a rename that replaces nothing, nor second names.
const ONLY_COPIES: [&str; 2] = ["renameat2:error=EOPNOTSUPP", "link,linkat:error=EOPNOTSUPP"];

/// Write something just as long, and put the old date back.
fn edit_unseen(p: &Path, what: &str) {
    let was = fs::metadata(p).unwrap();
    assert_eq!(was.len(), what.len() as u64);
    let mut f = fs::File::options().write(true).open(p).unwrap();
    f.write_all(what.as_bytes()).unwrap();
    f.set_times(fs::FileTimes::new().set_accessed(was.accessed().unwrap()).set_modified(was.modified().unwrap()))
        .unwrap();
}

#[test]
fn n06_an_edit_while_a_name_is_changed_by_copying_is_kept() {
    std::thread::scope(|s| {
        for how in ["edited", "replaced", "removed"] {
            // The first one that is written, or the second.
            for (job, nth) in [("rename", 1), ("swap", 1), ("swap", 2), ("two", 2)] {
                s.spawn(move || {
                    let Some(b) = Bench::new() else { return };
                    let source = if job == "swap" && nth == 2 || job == "two" { "b" } else { "a" };
                    put(&b.p("a"), "ORIGINAL");
                    if job != "rename" {
                        put(&b.p("b"), if source == "b" { "ORIGINAL" } else { "SECOND" });
                    }
                    if source == "b" {
                        put(&b.p("a"), "FIRST");
                    }
                    let faults = [&ONLY_COPIES[..], &["fsync:delay_enter=500000"]].concat();
                    let r = b.run_while(job, &faults, || {
                        // Its contents are somewhere else as well by now.
                        let copied = |x: &(String, String)| x.1 == "ORIGINAL" && x.0 != source;
                        until("a copy", || texts(b.d.path()).iter().any(copied));
                        match how {
                            "edited" => edit_unseen(&b.p(source), "NEW-DATA"),
                            "replaced" => {
                                put(&b.p("new"), "NEW-DATA");
                                fs::rename(b.p("new"), b.p(source)).unwrap();
                            }
                            _ => fs::remove_file(b.p(source)).unwrap(),
                        }
                    });
                    let id = format!("{job}, step {nth}, {how}: {}", r.all);
                    assert!(r.end, "{id}");
                    let now = texts(b.d.path());
                    let at = |t: &str| now.iter().any(|x| x.1 == t && !x.0.contains(".platter-"));
                    if how == "removed" {
                        // Whoever removed it cannot be given back less than all of it.
                        assert!(now.iter().all(|x| !x.1.is_empty() || x.0.starts_with("state")), "{id}: {now:?}");
                    } else {
                        assert!(at("NEW-DATA"), "{id}: the latest version is gone: {now:?}");
                        assert!(!r.errors.is_empty(), "{id}: nobody was told");
                    }
                    for t in ["FIRST", "SECOND"] {
                        let was = (t == "FIRST") == (source == "b") && job != "rename";
                        assert!(!was || at(t), "{id}: {now:?}");
                    }
                });
            }
        }
    });
}

/// The second name cannot be given, so the first one is taken back. Somebody
/// edits that file just then.
#[test]
fn n06_an_edit_while_names_are_given_back_is_kept() {
    let Some(b) = Bench::new() else { return };
    put(&b.p("a"), "ORIGINAL");
    put(&b.p("b"), "SECOND");
    let faults = [&ONLY_COPIES[..], &["fsync:delay_enter=400000"]].concat();
    let was = fs::metadata(b.p("a")).unwrap().created().unwrap();
    let r = b.run_while("two", &faults, || {
        until("the first copy", || b.p("x").exists());
        fs::remove_file(b.p("b")).unwrap();
        // It goes and comes back within a moment, so look at which one it is.
        let another = || fs::metadata(b.p("a")).is_ok_and(|m| m.created().unwrap() != was);
        until("the first name to be given back", || another() && text(b.p("a")) == "ORIGINAL");
        if b.p("x").exists() {
            edit_unseen(&b.p("x"), "NEW-DATA");
        }
    });
    let now = texts(b.d.path());
    assert!(r.end && !r.errors.is_empty(), "{}", r.all);
    assert!(now.iter().any(|x| x.1 == "NEW-DATA" && !x.0.contains(".platter-")), "{now:?} {}", r.all);
}

/// Somebody else takes the name while the copy for it is made.
#[test]
fn n06_a_name_that_is_taken_meanwhile_is_not_written_over() {
    let Some(b) = Bench::new() else { return };
    put(&b.p("a"), "ORIGINAL");
    let faults = [&ONLY_COPIES[..], &["fsync:delay_enter=500000"]].concat();
    let r = b.run_while("rename", &faults, || {
        until("a copy", || texts(b.d.path()).iter().filter(|x| x.1 == "ORIGINAL").count() == 2);
        put(&b.p("new"), "UNRELATED");
        fs::rename(b.p("new"), b.p("b")).unwrap();
    });
    assert!(r.end, "{}", r.all);
    assert_eq!((text(b.p("a")), text(b.p("b"))), ("ORIGINAL".into(), "UNRELATED".into()), "{}", r.all);
    assert!(!r.errors.is_empty(), "nobody was told");
}

/// Rights that cannot be written must not end up wider than they were, not even
/// for a moment.
#[test]
fn n09_a_name_that_is_changed_by_copying_never_opens_a_file_to_others() {
    std::thread::scope(|s| {
        for mode in [0o600, 0o640, 0o400, 0o604, 0o751] {
            for mask in ["0", "22", "77", "277"] {
                for fault in ["fchmod:error=EIO", "fchmod:delay_enter=300000", "fsync:delay_enter=300000"] {
                    s.spawn(move || {
                        let Some(b) = Bench::new() else { return };
                        let f = put(&b.p("a"), "private");
                        fs::set_permissions(&f, fs::Permissions::from_mode(mode)).unwrap();
                        let faults = [&ONLY_COPIES[..], &[fault]].concat();
                        let widest = std::sync::atomic::AtomicU32::new(0);
                        let over = std::sync::atomic::AtomicBool::new(false);
                        use std::sync::atomic::Ordering::Relaxed;
                        let r = std::thread::scope(|s| {
                            // Whatever has another name in there meanwhile.
                            s.spawn(|| {
                                while !over.load(Relaxed) {
                                    for e in fs::read_dir(b.d.path()).unwrap().flatten() {
                                        if e.file_name() != "a" && e.file_type().is_ok_and(|t| t.is_file()) {
                                            let m = e.metadata().map_or(0, |m| m.mode() & 0o777);
                                            widest.fetch_or(m, Relaxed);
                                        }
                                    }
                                    std::thread::sleep(Duration::from_micros(300));
                                }
                            });
                            let r = b.run(&format!("rename with umask {mask}"), &faults);
                            over.store(true, Relaxed);
                            r
                        });
                        let id = format!("{mode:o}, umask {mask}, {fault}: {}", r.all);
                        assert!(r.end, "{id}");
                        // Our own access while it is written harms nobody.
                        assert_eq!(widest.load(Relaxed) & 0o077 & !mode, 0, "{id}: open to others for a moment");
                        // One that is right from the start needs no such call.
                        let made = 0o600 & !u32::from_str_radix(mask, 8).unwrap();
                        if fault.contains("error") && made != mode {
                            assert!(!r.errors.is_empty(), "{id}: nobody was told");
                            assert_eq!(seen(b.d.path()), ["a"], "{id}");
                            assert_eq!(fs::metadata(&f).unwrap().mode() & 0o7777, mode, "{id}");
                        } else {
                            assert_eq!(seen(b.d.path()), ["b"], "{id}");
                            assert_eq!(fs::metadata(b.p("b")).unwrap().mode() & 0o7777, mode, "{id}");
                        }
                    });
                }
            }
        }
    });
}

/// An entry of a list of finer rights. It is for ourselves, as a sandbox knows
/// nobody else and refuses the others.
fn finer() -> String {
    format!("user:{}:r--", rustix::process::getuid().as_raw())
}

/// Give a file such a list. Its own group may do nothing then, although the usual
/// rights look as if it could read. `false` if there is no such thing here.
fn finer_rights(f: &Path) -> bool {
    let ok = Command::new("setfacl").args(["-m", &format!("{},g::---,o::---", finer())]).arg(f).status();
    let ok = ok.is_ok_and(|s| s.success());
    if !ok {
        eprintln!("skipped: no finer rights here");
    }
    ok
}

/// The usual rights alone would let the group read it, so the list comes first.
#[test]
fn n09_a_copy_is_never_open_to_a_group_that_the_list_keeps_out() {
    for job in ["copy near", "far copy", "far"] {
        for slow in ["fchmod:delay_exit=300000", "setxattr,lsetxattr,fsetxattr:delay_enter=300000"] {
            let Some(b) = Bench::new() else { return };
            let Some(far) = &b.far else { return };
            let f = put(&b.p("from/x"), "private");
            fs::create_dir(b.p("to")).unwrap();
            fs::set_permissions(&f, fs::Permissions::from_mode(0o600)).unwrap();
            if !finer_rights(&f) {
                return;
            }
            let to = if job == "copy near" { b.p("to") } else { far.path().to_path_buf() };
            let over = std::sync::atomic::AtomicBool::new(false);
            use std::sync::atomic::Ordering::Relaxed;
            let (r, (seen, open)) = std::thread::scope(|s| {
                let watch = s.spawn(|| {
                    let (mut seen, mut open) = (0, false);
                    while !over.load(Relaxed) {
                        for e in fs::read_dir(&to).unwrap().flatten() {
                            // In this order: the list brings these rights along.
                            let group = e.metadata().is_ok_and(|m| m.is_file() && m.mode() & 0o070 != 0);
                            let list = rustix::fs::lgetxattr(e.path(), "system.posix_acl_access", &mut [0u8; 256][..]);
                            seen += 1;
                            open |= group && list == Err(rustix::io::Errno::NODATA);
                        }
                        std::thread::sleep(Duration::from_micros(300));
                    }
                    (seen, open)
                });
                let r = b.run(job, &[slow]);
                over.store(true, Relaxed);
                (r, watch.join().unwrap())
            });
            let id = format!("{job}, {slow}: {}", r.all);
            assert!(r.end && r.errors.is_empty(), "{id}");
            assert!(seen > 100, "{id}: nobody has looked");
            assert!(!open, "{id}: open to its group for a moment");
            assert_eq!(fs::metadata(to.join("x")).unwrap().mode() & 0o7777, 0o640, "{id}");
        }
    }
}

/// The same for the finer rights, where a drive has them.
#[test]
fn n09_rights_for_certain_users_are_kept_or_the_original_is() {
    let list = |p: &Path| {
        let o = Command::new("getfacl").args(["--omit-header", "--numeric", "--absolute-names"]).arg(p).output();
        o.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let entry = finer();
    const LIST: &str = "setxattr,lsetxattr,fsetxattr:error=EIO";
    const MODE: &str = "fchmod:error=EIO";
    // The list brings the usual rights along, so there is no need to set these
    // as well. Only what no list can say has to be: here, the sticky bit.
    for (mode, fault, kept) in [
        (0o600, None, false),
        (0o1600, None, false),
        (0o600, Some(LIST), true),
        (0o600, Some(MODE), false),
        (0o1600, Some(MODE), true),
    ] {
        let Some(b) = Bench::new() else { return };
        let f = put(&b.p("a"), "private");
        fs::set_permissions(&f, fs::Permissions::from_mode(mode)).unwrap();
        if !finer_rights(&f) {
            return;
        }
        let rights = |p: &Path| (list(p).unwrap(), fs::metadata(p).unwrap().mode() & 0o7777);
        let was = rights(&f);
        assert!(was.0.contains(&entry) && was.1 == mode | 0o040, "{was:?}");
        let r = b.run("rename", &[&ONLY_COPIES[..], &fault.into_iter().collect::<Vec<_>>()].concat());
        let id = format!("{mode:o}, {fault:?}: {}", r.all);
        assert!(r.end, "{id}");
        let now = if kept { "a" } else { "b" };
        assert_eq!(r.errors.is_empty(), !kept, "{id}");
        assert_eq!(seen(b.d.path()), [now], "{id}");
        assert_eq!((rights(&b.p(now)), text(b.p(now))), (was, "private".into()), "{id}");
    }
}

/// N14: a drive that cannot give a file two names gets two files, and nothing is
/// wrong with that.
#[test]
fn n14_without_second_names_there_are_two_files() {
    for job in ["far copy", "far"] {
        let Some(b) = Bench::new() else { return };
        let Some(far) = &b.far else { return };
        let one = put(&b.p("from/x/one"), "the same");
        fs::hard_link(&one, b.p("from/x/two")).unwrap();
        let r = b.run(job, &["link,linkat:error=EPERM"]);
        assert!(r.end && r.errors.is_empty(), "{job}: {}", r.all);
        assert!(r.all.contains("apart 1\n"), "{job}: not said");
        let at = |n: &str| far.path().join("x").join(n);
        assert_eq!((text(at("one")), text(at("two"))), ("the same".into(), "the same".into()));
        let (a, c) = (fs::metadata(at("one")).unwrap(), fs::metadata(at("two")).unwrap());
        assert!(a.ino() != c.ino() && (a.nlink(), c.nlink()) == (1, 1), "{job}");
        assert_eq!(b.p("from/x").exists(), job == "far copy");
    }
}

// ------------------------------------------------------- B16: names in a circle

#[test]
fn b16_killed_in_the_middle_of_swapping_names() {
    for (job, n) in [("swap", 2), ("circle", 3), ("undo swap", 2)] {
        // A circle takes one step more than there are items.
        let steps = if job == "undo swap" { 2 * (n + 1) } else { n + 1 };
        for when in 1..=steps + 1 {
            let Some(b) = Bench::new() else { return };
            let all: Vec<&str> = ["a", "b", "c"][..n].to_vec();
            for x in &all {
                put(&b.p(x), x);
            }
            let r = b.run(job, &[&format!("renameat2:signal=SIGKILL:when={when}")]);
            assert_eq!(r.end, when > steps, "{job} {when}: {}", r.all);
            let c = b.run("clean", &[]);
            assert!(c.end, "{}", c.all);
            let id = format!("{job}, killed at step {when}: {}", c.all);
            assert_eq!(seen(b.d.path()), all, "{id}");
            let now: Vec<String> = all.iter().map(|x| text(b.p(x))).collect();
            let mut turned = all.clone();
            turned.rotate_right(1);
            // All of it, or none of it. Never some of it.
            assert!(now == all || now == turned, "{id}: {now:?}");
            assert_eq!(names(&b.p("state/platter/unfinished")), Vec::<String>::new(), "{id}");
        }
    }
}

/// Notes are for what was cut short. Whatever has ended leaves none, also if
/// there was nothing to write down.
#[test]
fn finished_work_leaves_no_notes() {
    for job in ["move", "far", "copy near", "swap", "rename", "trash", "restore", "save", "clean"] {
        let Some(b) = Bench::new() else { return };
        if job == "far" && b.far.is_none() {
            continue;
        }
        for x in ["a", "from/x/a", "from/x/s/b", "to/other"] {
            put(&b.p(x), x);
        }
        if job == "swap" {
            put(&b.p("b"), "b");
        }
        if job == "restore" {
            assert!(b.run("trash", &[]).errors.is_empty());
        }
        let r = b.run(job, &[]);
        assert!(r.end && r.errors.is_empty(), "{job}: {}", r.all);
        let notes = b.p("state/platter/unfinished");
        assert!(!notes.exists() || names(&notes).is_empty(), "{job}: {:?}", names(&notes));
    }
}

#[test]
fn b16_what_cannot_be_put_back_is_named() {
    for job in ["swap", "circle"] {
        for from in 2..=3 {
            let Some(b) = Bench::new() else { return };
            let all: &[&str] = if job == "swap" { &["a", "b"] } else { &["a", "b", "c"] };
            for x in all {
                put(&b.p(x), x);
            }
            // From here on nothing works any more, not even going back.
            let r = b.run(job, &[&format!("renameat2:error=EIO:when={from}+")]);
            assert!(r.end && r.errors.len() == 1, "{}", r.all);
            let hidden: Vec<String> = seen(b.d.path()).into_iter().filter(|n| n.starts_with('.')).collect();
            assert_eq!(hidden.len(), 1, "{job} {from}");
            let e = &r.errors[0];
            assert!(!e.contains("Nothing was renamed") && e.contains(&hidden[0]), "{e}");
            assert!(e.contains("“a”"), "says what it was called: {e}");
            // The next start gets it right.
            let c = b.run("clean", &[]);
            assert_eq!(seen(b.d.path()), all, "{}", c.all);
            assert!(all.iter().all(|x| text(b.p(x)) == *x), "{job} {from}");
            assert!(c.all.contains(b.p("a").to_str().unwrap()), "{}", c.all);
        }
        // Failing once only: all is as before, and that is what it says.
        for when in 1..=3 {
            let Some(b) = Bench::new() else { return };
            for x in ["a", "b", "c"] {
                put(&b.p(x), x);
            }
            let r = b.run(job, &[&format!("renameat2:error=EIO:when={when}")]);
            assert!(r.errors[0].contains("Nothing was renamed"), "{}", r.all);
            assert_eq!(seen(b.d.path()), ["a", "b", "c"]);
            assert!(["a", "b", "c"].iter().all(|x| text(b.p(x)) == *x));
        }
    }
}

/// Somebody has put something new where the item has to go back to.
#[test]
fn b16_the_old_name_is_taken_by_then() {
    let Some(b) = Bench::new() else { return };
    put(&b.p("a"), "a");
    put(&b.p("b"), "b");
    b.run("swap", &["renameat2:signal=SIGKILL:when=2"]);
    put(&b.p("a"), "UNRELATED");
    let c = b.run("clean", &[]);
    assert_eq!(seen(b.d.path()), ["a", "a_2", "b"], "{}", c.all);
    assert_eq!(["a", "a_2", "b"].map(|n| text(b.p(n))), ["UNRELATED", "a", "b"]);
    assert!(c.all.contains("a_2"), "it is not said: {}", c.all);
}

// ------------------------------------------------- B18: replacing that fails

#[test]
fn b18_a_replacement_that_fails_puts_the_old_one_back() {
    for job in ["move", "restore", "copy near"] {
        for (fault, back) in [("renameat2:error=EIO:when=2", true), ("renameat2:error=EIO:when=2+", false)] {
            let Some(b) = Bench::new() else { return };
            let x = put(&b.p("from/x"), "new");
            let old = match job {
                "move" | "copy near" => put(&b.p("to/x"), "old"),
                _ => {
                    assert!(b.run("trash", &[]).errors.is_empty());
                    put(&x, "old")
                }
            };
            let r = b.run(job, &[fault]);
            let id = format!("{job}, {fault}: {}", r.all);
            assert!(r.end && r.errors.len() == 1, "{id}");
            if back {
                assert_eq!(text(&old), "old", "{id}");
                assert!(!r.errors[0].contains("in the Trash now"), "{id}");
            } else {
                assert!(!old.exists() && r.errors[0].contains("in the Trash now"), "{id}");
            }
            // Nothing is lost in any case.
            let files = b.p("data/Trash/files");
            let mut all: Vec<String> = b.trashed().iter().map(|n| text(files.join(n))).collect();
            all.extend([&x, &old].iter().filter(|p| p.exists()).map(text));
            assert!(all.iter().any(|t| t == "new") && all.iter().any(|t| t == "old"), "{id}: {all:?}");
        }
    }
}

// --------------------------------------------------------------- saving (B05)

#[test]
fn saving_that_fails_leaves_the_old_file() {
    // Which call gives a new name depends on the processor: ARM has no `rename`.
    const RENAME: &str = "rename,renameat,renameat2:error=EIO";
    for fault in ["write:error=ENOSPC:when=2+", "fsync:error=EIO", RENAME] {
        let Some(b) = Bench::new() else { return };
        put(&b.p("a"), "old");
        let r = b.run("save", &[fault]);
        // The report itself is written too, so only look at the files.
        let _ = r;
        assert_eq!(text(b.p("a")), "old", "{fault}");
        assert_eq!(seen(b.d.path()), ["a"], "{fault}: something is left");
    }
}
