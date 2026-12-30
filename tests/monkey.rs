//! Random keys, clicks, drags and changes from outside, thousands of them, on
//! the real window. Nothing may panic, no frame may take long, and in the end
//! the content of every file must still be somewhere: this never says yes to
//! deleting something for good.
//!
//! It clicks on anything, also on drives. So it only runs in a sandbox that has
//! none: `scripts/test-monkey.sh`. `PLATTER_SEED` repeats one run.

mod common;
#[path = "common/win.rs"]
mod win;

use std::collections::VecDeque;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use eframe::egui::{self, Event, Key, Modifiers, MouseWheelUnit, PointerButton, Pos2, pos2, vec2};
use egui_kittest::kittest::NodeT;
use platter::core::config::Config;

use common::*;
use win::Win;

static PANICS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Small, and the same on every computer.
struct Dice(u64);
impl Dice {
    fn roll(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % n
    }
    fn of<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.roll(v.len())]
    }
    fn chance(&mut self, one_in: usize) -> bool {
        self.roll(one_in) == 0
    }
}

const KEYS: [Key; 44] = {
    use Key::*;
    [
        ArrowDown, ArrowUp, ArrowLeft, ArrowRight, ArrowDown, ArrowDown, PageDown, PageUp, Home, End, Enter, Enter,
        Escape, Escape, Tab, Backspace, Delete, F1, F2, F3, F4, F5, F6, F9, F10, F11, Menu, Space, A, B, D, F, H, I, J,
        L, N, R, T, U, W, Z, Comma, Num0,
    ]
};
const WORDS: [&str; 14] = [
    "a",
    "x",
    " ",
    ".",
    "/",
    "..",
    "~",
    "file",
    "naïve ☃",
    "日本",
    "/tmp",
    "\u{202e}",
    "very long name that goes on and on",
    "*",
];

fn places(n: egui_kittest::Node<'_>, out: &mut Vec<Pos2>) {
    if !n.accesskit_node().label().unwrap_or_default().is_empty() {
        out.push(n.rect().center());
    }
    n.children().for_each(|c| places(c, out));
}

/// What a user could do next.
fn act(w: &mut Win, d: &mut Dice, dir: &Path, size: &mut egui::Vec2, at: &mut Pos2) -> String {
    let any = |d: &mut Dice, s: egui::Vec2| pos2(d.roll(s.x as usize + 1) as f32, d.roll(s.y as usize + 1) as f32);
    let m = match d.roll(12) {
        0..=5 => Modifiers::NONE,
        6..=8 => Modifiers::COMMAND,
        9 => Modifiers::SHIFT,
        10 => Modifiers::ALT,
        _ => Modifiers::COMMAND | Modifiers::SHIFT,
    };
    match d.roll(100) {
        0..=34 => {
            let k = d.of(&KEYS);
            w.key(m, k);
            format!("key {m:?} {k:?}")
        }
        35..=59 => {
            // Somewhere, or on something that has a name.
            let named: Vec<Pos2> = if d.chance(2) {
                let mut v = Vec::new();
                places(w.h.root(), &mut v);
                v
            } else {
                Vec::new()
            };
            let p = if named.is_empty() { any(d, *size) } else { d.of(&named) };
            let b = d.of(&[
                PointerButton::Primary,
                PointerButton::Primary,
                PointerButton::Secondary,
                PointerButton::Middle,
            ]);
            let n = if d.chance(4) { 2 } else { 1 };
            w.h.event(Event::PointerMoved(p));
            for _ in 0..n {
                for pressed in [true, false] {
                    w.h.event_modifiers(Event::PointerButton { pos: p, button: b, pressed, modifiers: m }, m);
                }
            }
            w.steps(2);
            *at = p;
            format!("{n} x {b:?} {m:?} at {p:?}")
        }
        60..=67 => {
            let to = any(d, *size);
            let b = PointerButton::Primary;
            w.event(Event::PointerButton { pos: *at, button: b, pressed: true, modifiers: m });
            for k in 1..=3 {
                w.event(Event::PointerMoved(at.lerp(to, k as f32 / 3.0)));
            }
            w.event(Event::PointerButton { pos: to, button: b, pressed: false, modifiers: m });
            let s = format!("drag from {at:?} to {to:?}");
            *at = to;
            s
        }
        68..=73 => {
            let delta = vec2(0.0, d.of(&[-3.0, -1.0, 1.0, 3.0]));
            let phase = egui::TouchPhase::Move;
            let source = egui::MouseWheelSource::Wheel;
            w.event(Event::MouseWheel { source, unit: MouseWheelUnit::Line, delta, phase, modifiers: m });
            format!("wheel {delta:?} {m:?}")
        }
        74..=79 => {
            let s = d.of(&WORDS);
            w.write(s);
            format!("write {s:?}")
        }
        80..=87 => {
            let e = d.of(&[0, 1, 2, 2]);
            match e {
                0 => w.event(Event::Copy),
                1 => w.event(Event::Cut),
                _ => w.event(Event::Paste(w.clip.clone())),
            }
            format!("clipboard {e}")
        }
        88..=93 => {
            // Another program changes the folder. It only adds.
            let n = format!("other {}", d.roll(30));
            let p = dir.join(&n);
            if d.chance(3) {
                drop(fs::create_dir(&p))
            } else if !p.exists() {
                drop(fs::write(&p, "from outside"))
            }
            format!("outside {n}")
        }
        94..=95 => {
            *size = vec2(d.of(&[200.0, 420.0, 900.0, 1600.0]), d.of(&[150.0, 400.0, 700.0, 1100.0]));
            w.h.set_size(*size);
            w.steps(2);
            format!("size {size:?}")
        }
        96 => {
            let on = d.chance(2);
            w.event(Event::WindowFocused(on));
            format!("focus {on}")
        }
        _ => {
            std::thread::sleep(Duration::from_millis(15));
            w.steps(3);
            "wait".into()
        }
    }
}

/// Every file below, also in folders whose rights the test has changed.
fn contents(dir: &Path, out: &mut Vec<String>, deep: usize) {
    let Ok(m) = fs::symlink_metadata(dir) else { return };
    if !m.is_dir() || deep > 60 {
        return;
    }
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        match e.file_type() {
            Ok(t) if t.is_dir() => contents(&p, out, deep + 1),
            Ok(t) if t.is_file() => {
                let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o600));
                if e.metadata().is_ok_and(|m| m.len() < 200)
                    && let Ok(s) = fs::read_to_string(&p)
                {
                    out.push(s);
                }
            }
            _ => {}
        }
    }
}

/// How many files and folders there are, but no more than `most`.
fn count(dir: &Path, most: usize) -> usize {
    let mut n = 0;
    let mut open = vec![dir.to_path_buf()];
    while let Some(d) = open.pop() {
        for e in fs::read_dir(&d).into_iter().flatten().flatten() {
            n += 1;
            if n >= most {
                return n;
            }
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                open.push(e.path());
            }
        }
    }
    n
}

/// Everywhere the sandbox can be written to.
const TOPS: [&str; 9] = ["/home", "/tmp", "/dev/shm", "/media", "/mnt", "/run", "/var", "/root", "/srv"];
/// More than this is not worth its memory: copies of copies double every time.
const MOST: usize = 20_000;

/// The mounts that a wrong click could harm: everything that can be written to
/// and does not vanish with the sandbox. `mounts` is `/proc/self/mountinfo`.
fn harmed(mounts: &str, writable: impl Fn(&str) -> bool) -> Vec<String> {
    // In memory, or made up by the kernel.
    let own = ["tmpfs", "devtmpfs", "devpts", "proc", "sysfs", "mqueue", "cgroup", "cgroup2"];
    // Of several mounts at one place only the last can be reached.
    let mut top = std::collections::BTreeMap::new();
    for l in mounts.lines() {
        let (left, right) = l.split_once(" - ").expect("a line of mountinfo");
        let at = left.split(' ').nth(4).expect("a place").replace("\\040", " ");
        top.insert(at, right.split(' ').next().unwrap_or_default());
    }
    top.into_iter().filter(|(at, kind)| !own.contains(kind) && writable(at)).map(|(at, _)| at).collect()
}

/// No drive, no home folder, and nothing from outside that can be written to,
/// whatever the environment says.
fn in_sandbox() -> bool {
    if std::env::var_os("PLATTER_SANDBOX").is_none() {
        return false;
    }
    let mounts = fs::read_to_string("/proc/self/mountinfo").unwrap();
    let harm = harmed(&mounts, |p| rustix::fs::access(p, rustix::fs::Access::WRITE_OK).is_ok());
    assert!(!mounts.trim().is_empty() && harm.is_empty(), "this is no sandbox, these can be written to: {harm:?}");
    for d in ["/home", "/media", "/mnt", "/run/media"] {
        assert!(fs::read_dir(d).map_or(true, |mut l| l.next().is_none()), "this is no sandbox, {d} is not empty");
    }
    true
}

#[test]
fn knows_what_is_no_sandbox() {
    let mounts = "\
22 1 259:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
23 22 0:5 / /dev rw - devtmpfs udev rw
24 22 259:4 / /home rw,relatime shared:2 - ext4 /dev/sda4 rw
25 22 8:1 / /media/me/My\\040Stick rw - vfat /dev/sdb1 rw
26 22 0:30 / /tmp rw - tmpfs tmpfs rw
";
    assert_eq!(harmed(mounts, |_| true), ["/", "/home", "/media/me/My Stick"]);
    assert_eq!(harmed(mounts, |p| p == "/home"), ["/home"]);
    assert!(harmed(mounts, |_| false).is_empty());
    // An empty home in memory over the real one, and the other way round.
    let over = |a: &str, b: &str| format!("1 0 0:1 / /home rw - {a} x rw\n2 1 0:2 / /home rw - {b} y rw\n");
    assert!(harmed(&over("ext4", "tmpfs"), |_| true).is_empty());
    assert_eq!(harmed(&over("tmpfs", "ext4"), |_| true), ["/home"]);
}

#[test]
fn random_use() {
    if !in_sandbox() {
        eprintln!("skipped: only in a sandbox, see scripts/test-monkey.sh");
        return;
    }
    // "New window" starts this program once more, which here is this test: that
    // one must find no sandbox and end.
    // SAFETY: no other thread runs yet.
    unsafe { std::env::remove_var("PLATTER_SANDBOX") };
    std::panic::set_hook(Box::new(|p| {
        // Where in our own code it was.
        let trace = std::backtrace::Backtrace::force_capture().to_string();
        let ours = trace.lines().filter(|l| l.contains("at ") && l.contains("src/") && !l.contains("/.cargo/"));
        let ours: Vec<&str> = ours.filter(|l| !l.contains("/rustc/")).take(6).map(str::trim).collect();
        PANICS.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{p}\n  {}", ours.join("\n  ")));
    }));
    let secs = std::env::var("PLATTER_SECONDS").ok().and_then(|s| s.parse().ok()).unwrap_or(30);
    let one: Option<u64> = std::env::var("PLATTER_SEED").ok().and_then(|s| s.parse().ok());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() % 100_000;
    let seeds: Vec<u64> = one.map_or_else(|| (1..=8).map(|k| k * 1_000_000 + now).collect(), |s| vec![s]);
    let t = setup();
    let results: Vec<_> = std::thread::scope(|s| {
        let all: Vec<_> = seeds
            .iter()
            .map(|&seed| {
                let dir = t.path().join(format!("run {seed}"));
                let run = move || one_run(seed, &dir, Duration::from_secs(secs));
                (seed, std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, run).unwrap())
            })
            .collect();
        all.into_iter().map(|(seed, h)| (seed, h.join())).collect()
    });
    let mut bad = false;
    let mut steps = 0;
    let mut runs = Vec::new();
    for (seed, r) in results {
        match r {
            Ok(run) => {
                eprintln!("seed {seed}: {} actions", run.actions);
                steps += run.actions;
                runs.push((seed, run));
            }
            Err(_) => {
                eprintln!("seed {seed} FAILED");
                bad = true;
            }
        }
    }
    // Only now that every window has stopped: while one of them moves a folder,
    // it can go from where nobody has looked yet to where somebody already has.
    let mut have = Vec::new();
    for top in TOPS {
        contents(&PathBuf::from(top), &mut have, 0);
    }
    let have: std::collections::HashSet<String> = have.into_iter().collect();
    for (seed, run) in &runs {
        let lost: Vec<_> = run.want.iter().filter(|t| !have.contains(*t)).collect();
        if !lost.is_empty() {
            bad = true;
            eprintln!("seed {seed}: LOST {lost:?}");
        }
    }
    if bad {
        for (seed, run) in &runs {
            eprintln!("seed {seed}, at last: {:#?}", run.last);
        }
    }
    // The usual one again, as ours would wait for the list that is read here.
    let _ = std::panic::take_hook();
    let p = std::mem::take(&mut *PANICS.lock().unwrap_or_else(|e| e.into_inner()));
    eprintln!("{steps} actions, {} panics", p.len());
    assert!(!bad && p.is_empty(), "{}", p.join("\n"));
}

/// What a window has left behind.
struct Run {
    actions: usize,
    /// What the files had in them at the beginning.
    want: Vec<String>,
    last: VecDeque<String>,
}

fn one_run(seed: u64, dir: &Path, time: Duration) -> Run {
    let mut d = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut want = Vec::new();
    for i in 0..40 {
        let sub = ["", "one", "one/two", "three"][i % 4];
        let text = format!("content {i} of {seed}");
        put(&dir.join(sub).join(format!("file {i:02}.{}", ["txt", "md", "png", "zip", ""][i % 5])), &text);
        want.push(text);
    }
    image::RgbImage::from_pixel(60, 40, image::Rgb([20, 90, 200])).save(dir.join("real.png")).unwrap();
    let mut size = vec2(1000.0, 700.0);
    let mut w = Win::with(Some(dir), Config { own_frame: seed.is_multiple_of(2), ..Config::default() }, size);
    w.until("the list", |w| w.sees("one"));
    let mut at = pos2(500.0, 300.0);
    let mut last: VecDeque<String> = VecDeque::new();
    let start = Instant::now();
    let mut n = 0;
    let mut slowest = (Duration::ZERO, String::new());
    while start.elapsed() < time {
        // Nothing is ever deleted for good, and Delete is not on offer blindly.
        if w.sees_part("for good?") || w.sees_part("Empty the Trash?") {
            w.key(Modifiers::NONE, Key::Escape);
            continue;
        }
        let t = Instant::now();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| act(&mut w, &mut d, dir, &mut size, &mut at)));
        let Ok(said) = r else {
            PANICS.lock().unwrap_or_else(|e| e.into_inner()).push(format!(
                "seed {seed}, action {n}, after:\n  {}",
                last.iter().cloned().collect::<Vec<_>>().join("\n  ")
            ));
            panic!("the window panicked");
        };
        if t.elapsed() > slowest.0 {
            slowest = (t.elapsed(), said.clone());
        }
        last.push_back(said);
        if last.len() > 25 {
            last.pop_front();
        }
        n += 1;
        if n % 50 == 0 && TOPS.iter().map(|t| count(Path::new(t), MOST)).sum::<usize>() >= MOST {
            eprintln!("seed {seed}: enough files after {n} actions");
            break;
        }
        // Back to work now and then, or it gets lost in some empty folder.
        if n % 400 == 0 {
            for _ in 0..4 {
                w.key(Modifiers::NONE, Key::Escape);
            }
            w.visit(dir);
        }
    }
    for _ in 0..6 {
        w.key(Modifiers::NONE, Key::Escape);
    }
    // A large copy may still be running. What it has not done yet is not needed.
    w.h.state_mut().stop_work();
    let left = Instant::now();
    while !w.h.state().idle() && left.elapsed() < Duration::from_secs(20) {
        // A question may still be open.
        w.key(Modifiers::NONE, Key::Escape);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(w.h.state().idle(), "seed {seed}: work never ended");
    drop(w);
    eprintln!("seed {seed}: slowest action {:?}: {}", slowest.0, slowest.1);
    assert!(slowest.0 < Duration::from_secs(3), "seed {seed}: the window stood still: {slowest:?}");
    Run { actions: n, want, last }
}
