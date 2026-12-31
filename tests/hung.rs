//! A drive that never answers, such as a server that is gone. Whatever is done
//! with it, the window goes on. These only run where `PLATTER_HUNG` names such a
//! drive, as `scripts/test-hung-drive.sh` makes it.

mod common;
#[path = "common/win.rs"]
mod win;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use eframe::App as _;
use eframe::egui::{Event, Key, Modifiers, vec2};
use platter::core::config::Config;

use common::*;
use win::{CTRL, NONE, Win};

/// Longer than any single picture may take.
const LIMIT: Duration = Duration::from_millis(1500);

/// When the window was last seen alive, and in the middle of what.
static ALIVE: Mutex<Option<(Instant, String)>> = Mutex::new(None);

fn hung() -> Option<PathBuf> {
    let d = PathBuf::from(std::env::var_os("PLATTER_HUNG")?);
    // Were the window to wait for the drive, this test would never end.
    std::thread::spawn(|| {
        loop {
            std::thread::sleep(Duration::from_millis(200));
            if let Some((t, what)) = &*ALIVE.lock().unwrap()
                && t.elapsed() > Duration::from_secs(25)
            {
                eprintln!("FAILED: the window hangs: {what}");
                std::process::exit(101);
            }
        }
    });
    let (tx, rx) = std::sync::mpsc::channel();
    let p = d.clone();
    std::thread::spawn(move || tx.send(fs::symlink_metadata(p).is_ok()));
    assert!(rx.recv_timeout(Duration::from_millis(500)).is_err(), "this drive answers");
    Some(d)
}

/// Do something, and look at the window for a while. Gives back the longest time
/// it did not react.
fn goes_on(w: &mut Win, what: &str, f: impl FnOnce(&mut Win)) -> Duration {
    let alive = || *ALIVE.lock().unwrap() = Some((Instant::now(), what.into()));
    alive();
    let t = Instant::now();
    f(w);
    let mut most = t.elapsed();
    for _ in 0..40 {
        alive();
        let t = Instant::now();
        w.steps(1);
        most = most.max(t.elapsed());
        std::thread::sleep(Duration::from_millis(5));
    }
    *ALIVE.lock().unwrap() = None;
    println!("{:>5} ms  {what}", most.as_millis());
    assert!(most < LIMIT, "{what}: the window stood still for {most:?}");
    most
}

/// Files in a folder that is there until `cut`. From then on it is on the drive
/// that does not answer.
struct Server {
    d: tempfile::TempDir,
    hung: PathBuf,
}

impl Server {
    fn new(hung: &Path) -> Self {
        let d = setup();
        for n in ["a.txt", "b.png", "c.mp4", "d.zip", "sub/inner"] {
            put(&d.path().join("good").join(n), n);
        }
        put(&d.path().join("local/x.txt"), "local");
        symlink("good", d.path().join("server")).unwrap();
        Self { d, hung: hung.into() }
    }
    fn at(&self) -> PathBuf {
        self.d.path().join("server")
    }
    fn cut(&self) {
        let new = self.d.path().join("new");
        symlink(self.hung.join("share"), &new).unwrap();
        fs::rename(new, self.at()).unwrap();
    }
}

#[test]
fn opening_it() {
    let Some(hung) = hung() else { return };
    let d = setup();
    put(&d.path().join("x.txt"), "x");
    symlink(&hung, d.path().join("link")).unwrap();
    let config = Config {
        pinned: vec![hung.clone()],
        tabs: vec![hung.clone(), d.path().into()],
        reopen: true,
        ..Default::default()
    };
    *ALIVE.lock().unwrap() = Some((Instant::now(), "starting there".into()));
    let t = Instant::now();
    let mut w = Win::with(Some(&hung), config.clone(), vec2(1100.0, 720.0));
    println!("{:>5} ms  starting there", t.elapsed().as_millis());
    goes_on(&mut w, "looking at it", |_| ());
    goes_on(&mut w, "back to the overview", |w| w.click("Overview"));
    goes_on(&mut w, "the pinned one", |w| w.click("hung"));
    goes_on(&mut w, "another tab", |w| w.key(CTRL, Key::T));
    goes_on(&mut w, "up from there", |w| w.key(Modifiers::ALT, Key::ArrowUp));
    goes_on(&mut w, "typing its path", |w| {
        w.key(CTRL, Key::L);
        w.key(CTRL, Key::A);
        w.write(&format!("{}/", hung.display()));
        w.steps(5);
        w.write("a");
        w.steps(5);
        w.key(NONE, Key::Enter);
    });
    goes_on(&mut w, "what is using the space there", |w| w.key(CTRL, Key::U));
    goes_on(&mut w, "away from it", |w| w.click("Home"));
    // The folder that it is in, with a link to it.
    let mut w = Win::open(Some(d.path()));
    goes_on(&mut w, "a folder with a link to it", |_| ());
    w.until("the other file", |w| w.sees("x.txt"));
    goes_on(&mut w, "the inside of the link", |w| {
        w.click("link");
        w.key(NONE, Key::Enter);
    });
}

#[test]
fn it_goes_away_while_it_is_open() {
    let Some(hung) = hung() else { return };
    let alt = Modifiers::ALT;
    type Do = fn(&mut Win);
    let ways: [(&str, Do); 14] = [
        ("looking again", |w| w.key(NONE, Key::F5)),
        ("selecting", |w| w.click("b.png")),
        ("properties", |w| w.key(Modifiers::ALT, Key::Enter)),
        ("quick look at text", |w| w.key(NONE, Key::Space)),
        ("quick look at a picture", |w| {
            w.click("b.png");
            w.key(NONE, Key::Space);
        }),
        ("quick look at an archive", |w| {
            w.click("d.zip");
            w.key(NONE, Key::Space);
        }),
        ("opening", |w| w.key(NONE, Key::Enter)),
        ("the menu", |w| w.key(NONE, Key::Menu)),
        ("renaming", |w| {
            w.key(NONE, Key::F2);
            w.write("other");
            w.key(NONE, Key::Enter);
        }),
        ("a new folder", |w| w.key(CTRL | Modifiers::SHIFT, Key::N)),
        ("to the Trash", |w| w.key(NONE, Key::Delete)),
        ("deleting for good", |w| w.key(Modifiers::SHIFT, Key::Delete)),
        ("duplicating", |w| w.key(CTRL, Key::D)),
        ("copying", |w| {
            w.event(Event::Copy);
            w.paste();
            assert!(w.sees("1 file job running"), "{}", w.tree());
        }),
    ];
    for (what, f) in ways {
        let s = Server::new(&hung);
        let mut w = Win::open(Some(&s.at()));
        w.until("the files", |w| w.sees("a.txt"));
        w.click("a.txt");
        s.cut();
        goes_on(&mut w, what, f);
        // And it can be left.
        goes_on(&mut w, "  then somewhere else", |w| {
            w.key(NONE, Key::Escape);
            w.key(NONE, Key::Escape);
            w.click("Overview");
            w.key(alt, Key::Home);
        });
    }
}

/// A job that is stuck there does not hold up others, and can be told to stop.
#[test]
fn work_that_is_stuck_there() {
    let Some(hung) = hung() else { return };
    let s = Server::new(&hung);
    let local = s.d.path().join("local");
    let mut w = Win::open(Some(&local));
    w.until("the file", |w| w.sees("x.txt"));
    w.click("x.txt");
    w.event(Event::Copy);
    s.cut();
    goes_on(&mut w, "pasting there", |w| {
        w.key(CTRL, Key::L);
        w.key(CTRL, Key::A);
        w.write(&s.at().display().to_string());
        w.key(NONE, Key::Enter);
        w.steps(20);
        w.paste();
    });
    assert!(w.sees("1 file job running"), "{}", w.tree());
    // Meanwhile, something else.
    let other = s.d.path().join("other");
    fs::create_dir(&other).unwrap();
    goes_on(&mut w, "pasting elsewhere", |w| {
        w.key(CTRL, Key::L);
        w.key(CTRL, Key::A);
        w.write(&other.display().to_string());
        w.key(NONE, Key::Enter);
        w.until("the empty folder", |w| !w.sees("x.txt") && w.sees("other"));
        w.paste();
    });
    w.until("the other copy", |_| other.join("x.txt").exists());
    assert!(w.sees("1 file job running"), "only the stuck one: {}", w.tree());
    // The end of the app: it waits, but not for ever.
    *ALIVE.lock().unwrap() = Some((Instant::now(), "closing with work that is stuck".into()));
    let t = Instant::now();
    w.h.state_mut().on_exit(None);
    println!("{:>5} ms  closing with work that is stuck", t.elapsed().as_millis());
    assert!(t.elapsed() < Duration::from_secs(16), "{:?}", t.elapsed());
    *ALIVE.lock().unwrap() = None;
    assert_eq!(text(local.join("x.txt")), "local");
}

/// Files on it are among the recent ones, the last one of all too, and one of them
/// through a link. The others are listed all the same.
#[test]
fn recent_files_on_it() {
    use platter::core::{recent, thumbs};
    let Some(hung) = hung() else { return };
    let d = setup();
    put(&d.path().join("here/x.txt"), "x");
    symlink(&hung, d.path().join("link")).unwrap();
    let t = |y| format!("20{y}-01-01T00:00:00Z");
    let mark = |p: &Path, y| {
        let (uri, t) = (thumbs::uri(p), t(y));
        format!("<bookmark href=\"{uri}\" added=\"{t}\" modified=\"{t}\" visited=\"{t}\"></bookmark>")
    };
    let marks = [
        mark(&hung.join("share/far.txt"), 26),
        mark(&d.path().join("link/other.txt"), 25),
        mark(&d.path().join("here/x.txt"), 24),
    ];
    let list = recent::file();
    fs::create_dir_all(list.parent().unwrap()).unwrap();
    fs::write(&list, format!("<xbel>{}</xbel>", marks.concat())).unwrap();
    let mut w = Win::open(None);
    goes_on(&mut w, "the recent files", |w| w.click("Recent"));
    w.until("the one that is here", |w| w.sees("x.txt"));
    // Nor does it keep others from being noted.
    let (l, h) = (list.clone(), hung.join("share/far.txt"));
    std::thread::spawn(move || recent::add(&l, &[h]));
    std::thread::sleep(Duration::from_millis(100));
    put(&d.path().join("here/y.txt"), "y");
    let (tx, rx) = std::sync::mpsc::channel();
    let (l, y) = (list.clone(), d.path().join("here/y.txt"));
    std::thread::spawn(move || tx.send(recent::add(&l, &[y]).is_ok()));
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(true), "noting another file waits for the drive");
    w.until("the new one", |w| w.sees("y.txt"));
    fs::remove_file(&list).unwrap();
}

/// F16: the settings are saved when the window closes. If the home folder is on
/// that drive, this must not keep the window for ever.
#[test]
fn settings_that_cannot_be_saved() {
    let Some(hung) = hung() else { return };
    let d = setup();
    let mut w = Win::open(Some(d.path()));
    let config = home().ancestors().nth(2).unwrap().join("config");
    fs::create_dir_all(&config).unwrap();
    goes_on(&mut w, "a change of a setting", |w| w.key(CTRL, Key::H));
    fs::rename(&config, config.with_extension("away")).unwrap();
    symlink(hung.join("config"), &config).unwrap();
    goes_on(&mut w, "another one, which cannot be saved", |w| w.key(CTRL, Key::H));
    w.key(CTRL, Key::Num2);
    *ALIVE.lock().unwrap() = Some((Instant::now(), "closing".into()));
    let t = Instant::now();
    w.h.state_mut().on_exit(None);
    println!("{:>5} ms  closing", t.elapsed().as_millis());
    assert!(t.elapsed() < Duration::from_secs(16), "{:?}", t.elapsed());
    *ALIVE.lock().unwrap() = None;
    fs::remove_file(&config).unwrap();
    fs::rename(config.with_extension("away"), &config).unwrap();
}
