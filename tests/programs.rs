//! Work that other programs do: what if they are missing, fail, talk nonsense
//! or never end? Stand-ins take the place of the real ones, which cannot be
//! reached from here at all.

mod common;

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant};

use common::*;
use platter::core::archive::{Secret, list};
use platter::core::drives::NotOpened;
use platter::core::ops::{Op, Outcome, Question, Reply};
use platter::core::{apps, custom_icon, drives, media, pages, thumbs};

/// The only programs there are during one test. One test at a time, as they all
/// share the search path.
struct Programs {
    bin: PathBuf,
    data: PathBuf,
    d: tempfile::TempDir,
    _alone: MutexGuard<'static, ()>,
}

impl Programs {
    fn none() -> Self {
        static ALONE: Mutex<()> = Mutex::new(());
        let alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
        let d = setup();
        // The data folder of these tests, which `setup` has checked.
        let (bin, data) = (d.path().join("bin"), home().ancestors().nth(2).unwrap().join("data"));
        fs::create_dir(&bin).unwrap();
        for old in ["applications", "gvfs-metadata"] {
            let _ = fs::remove_dir_all(data.join(old));
        }
        fs::create_dir_all(data.join("applications")).unwrap();
        // SAFETY: the other tests wait, and nothing of an earlier one is left
        // that would read the environment now.
        unsafe {
            std::env::set_var("PATH", &bin);
            std::env::set_var("XDG_DATA_DIRS", &data);
            std::env::set_var("XDG_CACHE_HOME", d.path().join("cache"));
            for k in ["TERMINAL", "XDG_CURRENT_DESKTOP", "DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY"] {
                std::env::remove_var(k);
            }
        }
        Self { bin, data, d, _alone: alone }
    }

    /// Add one. It notes how it was called, one word a line.
    fn add(&self, name: &str, script: &str) -> &Self {
        let p = self.bin.join(name);
        let log = self.log(name);
        let text = format!(
            "#!/bin/sh\n{{ [ $# = 0 ] || printf '%s\\n' \"$@\"; }} >>'{0}'\n: >'{0}.all'\n{script}\n",
            log.display()
        );
        fs::write(&p, text).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        self
    }

    fn log(&self, name: &str) -> PathBuf {
        self.d.path().join(format!("{name}.called"))
    }

    fn called(&self, name: &str) -> Vec<String> {
        let start = Instant::now();
        while !self.d.path().join(format!("{name}.called.all")).exists() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let b = fs::read(self.log(name)).unwrap_or_default();
        String::from_utf8_lossy(&b).lines().map(String::from).collect()
    }

    fn application(&self, id: &str, text: &str) -> apps::App {
        put(&self.data.join("applications").join(id), text);
        apps::App { id: id.into(), name: id.into(), icon: String::new() }
    }
}

/// A name that would do harm if a shell ever saw it.
const EVIL: &str = "-x; touch pwned $(touch pwned) `touch pwned` ' \" .txt";

fn wait(what: &str, f: impl Fn() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(10), "never happened: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn unpack(archive: &Path, to: &Path, answer: impl FnMut(&Question) -> Reply + Send + 'static) -> Outcome {
    asked(Op::Unpack { items: vec![archive.into()], to: to.into(), own_folder: false }, answer)
}
fn said(o: &Outcome) -> String {
    o.errors.iter().map(|e| e.1.as_str()).collect::<Vec<_>>().join(" / ")
}

#[test]
fn opening_without_any_program() {
    let p = Programs::none();
    let f = put(&p.d.path().join("a.txt"), "1");
    for (r, hint) in [
        (apps::open(&f), "xdg-utils"),
        (apps::open_uri("https://example.org"), "xdg-utils"),
        (apps::open(&p.d.path().join("gone")), "no longer exists"),
        (apps::terminal(p.d.path()).map_err(|e| e.to_string()), "No terminal"),
        (apps::open_as_root(p.d.path(), true, mpsc::channel().1), "pkexec"),
        (apps::pick_picture(&f).map(|_| ()), "zenity"),
        (drives::unmount("/dev/none"), "udisks2"),
        (pages::sizes(&f).map(|_| ()), "poppler"),
        (pages::office(&f).map(|_| ()), "LibreOffice"),
    ] {
        let e = r.unwrap_err();
        assert!(e.contains(hint), "{e:?} should name {hint:?}");
    }
    assert_eq!(apps::default_app("text/plain"), None);
    assert!(pages::draw(&f, 0, 100).is_none());
    assert!(media::probe(&f).is_none() && media::still(&f, 100).is_none());
    assert!(custom_icon::list(p.d.path()).is_empty());

    let broken = p.d.path().join("broken");
    symlink("nowhere", &broken).unwrap();
    assert!(apps::open(&broken).unwrap_err().contains("link"));
}

#[test]
fn opening_and_what_goes_wrong() {
    let p = Programs::none();
    let f = put(&p.d.path().join(EVIL), "1");
    p.add("xdg-open", "exit 0");
    apps::open(&f).unwrap();
    assert_eq!(p.called("xdg-open"), [f.to_str().unwrap()]);
    for (code, hint) in [(2, "not there"), (3, "No program was found"), (4, "Choose another")] {
        p.add("xdg-open", &format!("exit {code}"));
        let e = apps::open(&f).unwrap_err();
        assert!(e.contains(hint), "{code}: {e}");
        assert!(apps::open_uri("mailto:x").unwrap_err().contains(hint));
    }
    // One that goes on running is a success, and nobody waits for it.
    p.add("xdg-open", "exec /bin/sleep 6");
    let start = Instant::now();
    apps::open(&f).unwrap();
    assert!(start.elapsed() < Duration::from_secs(6));
    assert!(!p.d.path().join("pwned").exists());
}

#[test]
fn programs_from_the_menu() {
    let p = Programs::none();
    let editor = "[Desktop Entry]\nType=Application\nName=Editor\nIcon=ed\nExec=ed-it --new %F\n";
    let a = p.application("ed.desktop", editor);
    p.application("hidden.desktop", &editor.replace("Icon", "NoDisplay=true\nIcon"));
    p.application("broken.desktop", "nothing useful \0 here");
    p.application("nor.txt", editor);
    put(&p.data.join("applications/mimeinfo.cache"), "[MIME Cache]\ntext/plain=gone.desktop;ed.desktop;\n");
    assert_eq!(apps::all(), [apps::App { name: "Editor".into(), icon: "ed".into(), ..a.clone() }]);
    let f = put(&p.d.path().join(EVIL), "1");
    let found = apps::apps_for(&put(&p.d.path().join("no-kind"), "1"));
    assert_eq!(found[0].id, "ed.desktop");

    // Without gtk-launch its file is read here. Without xdg-open, too.
    p.add("ed-it", "");
    apps::open_with(&a, &[f.clone(), "/tmp".into()]).unwrap();
    assert_eq!(p.called("ed-it"), ["--new", f.to_str().unwrap(), "/tmp"]);
    apps::open(&f).unwrap();
    // One that takes a file at a time is started for each.
    p.add("one", "");
    let one = p.application("one.desktop", "[Desktop Entry]\nName=One\nExec=one --name=%c %u\n");
    apps::open_with(&one, &["/a b".into(), "/c".into()]).unwrap();
    wait("both", || p.called("one").len() >= 4);
    let mut called = p.called("one");
    called.sort();
    assert_eq!(called, ["--name=one.desktop", "--name=one.desktop", "file:///a%20b", "file:///c"]);
    // In a terminal, with its command as it is.
    p.add("xterm", "");
    let term = p.application("t.desktop", "[Desktop Entry]\nName=T\nExec=ed-it %f\nTerminal=true\n");
    apps::open_with(&term, std::slice::from_ref(&f)).unwrap();
    let called = p.called("xterm");
    assert_eq!((called[0].as_str(), called[1].as_str(), called[2].as_str()), ("-e", "sh", "-c"));
    assert_eq!(called[called.len() - 2..], ["ed-it", f.to_str().unwrap()]);

    // With gtk-launch.
    p.add("gtk-launch", "exit 0");
    apps::open_with(&a, std::slice::from_ref(&f)).unwrap();
    assert_eq!(p.called("gtk-launch"), ["ed.desktop", f.to_str().unwrap()]);

    p.add("gtk-launch", "exit 1");
    let gone = apps::App { id: "gone.desktop".into(), ..a.clone() };
    assert!(apps::open_with(&gone, std::slice::from_ref(&f)).unwrap_err().contains("not installed"));
    let lost = p.application("lost.desktop", "[Desktop Entry]\nName=L\nExec=no-such-thing\n");
    assert!(apps::open_with(&lost, std::slice::from_ref(&f)).unwrap_err().contains("not installed"));
    for bad in ["", "[Desktop Entry]\nName=x\n", "[Desktop Entry]\nExec=\"a\n", "[Desktop Entry]\nExec=\n"] {
        let b = p.application("bad.desktop", bad);
        assert!(apps::open_with(&b, std::slice::from_ref(&f)).unwrap_err().contains("description"), "{bad:?}");
    }
    assert!(!p.d.path().join("pwned").exists());
}

#[test]
fn the_usual_program() {
    let p = Programs::none();
    let a = apps::App { id: "ed.desktop".into(), name: "Editor".into(), icon: String::new() };
    assert!(apps::set_default("text/plain", &a).unwrap_err().contains("xdg-utils"));
    p.add("xdg-mime", "echo ed.desktop");
    assert_eq!(apps::default_app("text/plain").as_deref(), Some("ed.desktop"));
    apps::set_default("text/plain", &a).unwrap();
    assert_eq!(p.called("xdg-mime")[3..], ["default", "ed.desktop", "text/plain"]);
    p.add("gio", "echo 'gio: may not' >&2; exit 1");
    assert_eq!(apps::set_default("text/plain", &a), Err("gio: may not".into()));
    p.add("xdg-mime", "");
    assert_eq!(apps::default_app("text/plain"), None);
}

#[test]
fn a_terminal_starts_in_the_folder() {
    let p = Programs::none();
    let dir = p.d.path().join("a b");
    fs::create_dir(&dir).unwrap();
    p.add("ptyxis", "pwd >>\"$0.at\"; /bin/mv \"$0.at\" \"$0.where\"");
    apps::terminal(&dir).unwrap();
    assert_eq!(p.called("ptyxis"), [format!("--working-directory={}", dir.display())]);
    wait("the folder", || p.bin.join("ptyxis.where").exists());
    assert_eq!(text(p.bin.join("ptyxis.where")).trim(), dir.to_str().unwrap());
}

#[test]
fn as_root() {
    let p = Programs::none();
    let dir = p.d.path().join(EVIL);
    fs::create_dir(&dir).unwrap();
    put(&home().join(".Xauthority"), "");
    p.add("pkexec", "exit 0");
    apps::open_as_root(&dir, true, mpsc::channel().1).unwrap();
    let called = p.called("pkexec");
    assert_eq!(called[0], "env");
    assert!(called[1].starts_with("XAUTHORITY=") && called[1].ends_with("/.Xauthority"), "{called:?}");
    assert_eq!(called[called.len() - 2..], ["--dark", dir.to_str().unwrap()]);
    // Closing the question is no mistake.
    p.add("pkexec", "exit 126");
    apps::open_as_root(&dir, false, mpsc::channel().1).unwrap();
    p.add("pkexec", "exit 127");
    assert!(apps::open_as_root(&dir, false, mpsc::channel().1).unwrap_err().contains("password"));
    p.add("pkexec", "exit 1");
    assert!(apps::open_as_root(&dir, false, mpsc::channel().1).is_err());
    fs::remove_file(home().join(".Xauthority")).unwrap();
}

#[test]
fn choosing_a_picture() {
    let p = Programs::none();
    let near = p.d.path().join("x");
    p.add("kdialog", "printf '/a b/ü.png\\n'");
    assert_eq!(apps::pick_picture(&near), Ok(Some("/a b/ü.png".into())));
    p.add("zenity", "exit 1");
    assert_eq!(apps::pick_picture(&near), Ok(None));
    p.add("zenity", "exit 0");
    assert_eq!(apps::pick_picture(&near), Ok(None));
}

#[test]
fn icons_of_ones_own() {
    let p = Programs::none();
    let f = put(&p.d.path().join("a b"), "");
    assert!(custom_icon::set(&f, Some("face-smile")).is_err());
    p.add("gio", "");
    custom_icon::set(&f, Some("face-smile")).unwrap();
    custom_icon::set(&f, Some("/p q.png")).unwrap();
    custom_icon::set(&f, None).unwrap();
    let c = p.called("gio");
    assert_eq!(c.iter().filter(|w| *w == "-d").count(), 4);
    assert!(c.contains(&"file:///p%20q.png".into()) && c.contains(&"face-smile".into()));
    // Asked only if anything has one at all.
    let line = format!("file://{}/a%20b\\t0\\t(regular)\\tmetadata::custom-icon-name=face-smile", p.d.path().display());
    p.add("gio", &format!("printf '{line}\\nnonsense\\n'", line = line.replace('%', "%%")));
    assert!(custom_icon::list(p.d.path()).is_empty());
    put(&p.data.join("gvfs-metadata/home"), "xx custom-icon xx");
    let l = custom_icon::list(p.d.path());
    assert_eq!(l.get(OsStr::new("a b")).map(String::as_str), Some("face-smile"));
    p.add("gio", "echo 'not here' >&2; exit 2");
    assert_eq!(custom_icon::set(&f, None), Err("not here".into()));
}

#[test]
fn pages_of_documents() {
    let p = Programs::none();
    let f = put(&p.d.path().join("a.pdf"), "%PDF");
    p.add("pdfinfo", "echo 'Page 1 size: 100 x 200 pts'; echo 'Page 2 size: 300 x 200 pts'; echo 'Page 2 rot: 90'");
    assert_eq!(pages::sizes(&f), Ok(vec![(100.0, 200.0), (200.0, 300.0)]));
    p.add("pdfinfo", "echo 'Command Line Error: Incorrect password' >&2; exit 1");
    assert!(pages::sizes(&f).unwrap_err().contains("password"));
    p.add("pdfinfo", "/bin/head -c 3000000 /dev/urandom");
    assert!(pages::sizes(&f).unwrap_err().contains("cannot be read"));
    p.add("pdftoppm", "printf 'P6\\n1 1\\n255\\nabc'");
    assert_eq!(pages::draw(&f, 4, 100), Some((1, 1, b"abc\xff".to_vec())));
    assert_eq!(p.called("pdftoppm")[..4], ["-f", "5", "-l", "5"]);
    assert_eq!(thumbs::large(&f), Some((1, 1, b"abc\xff".to_vec())));
    for nonsense in ["", "P6", "P6\\n9 9\\n255\\nabc", "P6\\n99999999999 9\\n255\\n", "P5\\n1 1\\n255\\nabc"] {
        p.add("pdftoppm", &format!("printf '{nonsense}'"));
        assert_eq!(pages::draw(&f, 0, 100), None, "{nonsense}");
    }

    // LibreOffice writes a file; it is kept for the next time.
    let doc = put(&p.d.path().join("a.odt"), "x");
    p.add("libreoffice", "while [ \"$1\" != --outdir ]; do shift; done; echo made >\"$2/a.pdf\"");
    let made = pages::office(&doc).unwrap();
    assert_eq!(text(&made), "made\n");
    p.add("libreoffice", "exit 1");
    assert_eq!(pages::office(&doc), Ok(made));
    let other = put(&p.d.path().join("b.odt"), "xy");
    assert!(pages::office(&other).unwrap_err().contains("could not read"));
    assert_eq!(names(&p.d.path().join("cache/platter/office")).len(), 1, "work folders are removed");
}

#[test]
fn sound_and_video() {
    let p = Programs::none();
    let f = put(&p.d.path().join("a.mp4"), "x");
    let answer = "[STREAM]\ncodec_type=video\nwidth=64\nheight=32\navg_frame_rate=25/0\n[/STREAM]\n[STREAM]\ncodec_type=audio\n[/STREAM]\nduration=N/A\nTAG:title=T";
    p.add("ffprobe", &format!("echo '{answer}'"));
    let i = media::probe(&f).unwrap();
    assert!(i.audio && i.video == Some((64, 32)) && i.title == "T" && i.length == 0.0, "{i:?}");
    p.add("ffprobe", "exit 1");
    assert_eq!(media::probe(&f), None);

    p.add("ffmpeg", "printf 'P6 2 1 255 abcdefP6 2 1 255 ghijklP6 9999999999 9999999999 255 '");
    let wish = || media::Wish { from: 0.0, width: 100, sound: true, again: false };
    let mut play = media::Player::start(&f, &i, wish(), || ()).unwrap();
    let start = Instant::now();
    let mut seen = Vec::new();
    while !play.over() && start.elapsed() < Duration::from_secs(5) {
        seen.extend(play.frame());
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(seen.last(), Some(&(2, 1, b"ghijkl".to_vec())), "stops at the nonsense");
    // Closing it stops one that would go on for ever.
    p.add("ffmpeg", "while :; do printf 'P6 1 1 255 abc'; done");
    drop(media::Player::start(&f, &i, wish(), || ()));
    let music = media::Info { video: None, ..i };
    assert!(media::Player::start(&f, &music, wish(), || ()).is_none(), "nothing here can play sound");
}

#[test]
fn drives_that_do_not_answer() {
    let p = Programs::none();
    p.add("udisksctl", "echo 'Mounted /dev/x9 at /media/me/A stick.'");
    assert_eq!(drives::mount("/dev/x9"), Ok("/media/me/A stick".into()));
    assert_eq!(p.called("udisksctl"), ["mount", "-b", "/dev/x9"]);
    p.add("udisksctl", "echo 'Error unmounting /dev/x9: GDBus.Error:org.x.DeviceBusy: target is busy' >&2; exit 1");
    assert_eq!(drives::unmount("/dev/x9"), Err("target is busy".into()));
    p.add("udisksctl", "exit 1");
    assert!(drives::unmount("/dev/x9").unwrap_err().contains("did not respond"));
    p.add("udisksctl", "echo something else");
    assert_eq!(drives::mount("/dev/x9"), Err("something else".into()));
}

#[test]
fn looking_into_archives_with_7zip() {
    let p = Programs::none();
    let look = |a: &Path| {
        let c = list::Contents::default();
        let r = list::read(a, &c, || ());
        let items: Vec<_> = c.items.lock().unwrap().iter().map(|i| (i.name.clone(), i.size, i.dir)).collect();
        (r, items)
    };
    let a = put(&p.d.path().join("a.rar"), "Rar!\x1a\x07\x01\0");
    assert!(look(&a).0.unwrap_err().contains("7zip"));
    p.add("7z", "printf 'Path = d\\nSize = \\nFolder = +\\n\\nPath = d/f\\r\\nSize = 5\\r\\nFolder = -\\n'");
    assert_eq!(look(&a), (Ok(()), vec![("d".into(), 0, true), ("d/f".into(), 5, false)]));
    p.add("7z", "exit 2");
    assert!(look(&a).0.unwrap_err().contains("password"));
    // A package of Debian is read with its own program.
    let deb = put(&p.d.path().join("a.deb"), "!<arch>\ndebian-binary   ");
    p.add("dpkg-deb", "echo '-rw-r--r-- root/root 12 2024-01-01 10:00 ./usr/a b'");
    assert_eq!(look(&deb), (Ok(()), vec![("usr".into(), 0, true), ("usr/a b".into(), 12, false)]));
}

/// Unpacks one file and says beforehand that it is in the archive, with the date
/// it has there, as the real ones do.
const HALF: &str = "case $1 in lb) echo half; exit;; esac; echo x >half; /bin/touch -d 2020-02-02 half";

/// Somebody else puts something into the folder that a program unpacks to, and
/// changes something that it has made. Stopping it must not take that away.
#[test]
fn what_others_put_beside_what_a_program_unpacks_is_kept() {
    let p = Programs::none();
    let d = p.d.path().join("work");
    fs::create_dir(&d).unwrap();
    let a = put(&d.join("a.rar"), "Rar!\x1a\x07\x01\0");
    let make = "case $1 in lb) printf 'one\\ntwo\\nsub/three\\n'; exit;; esac; /bin/mkdir sub; \
                for f in one two sub/three; do echo x >$f; /bin/touch -d 2020-02-02 $f; done; echo >\"$0.done\"; \
                exec /bin/sleep 60";
    p.add("unrar", make);
    let progress = std::sync::Arc::new(platter::core::ops::Progress::default());
    let (q, ready, to) = (progress.clone(), p.bin.join("unrar.done"), d.clone());
    std::thread::spawn(move || {
        wait("it to have begun", || ready.exists());
        let part = fs::read_dir(&to).unwrap().flatten().find(|e| e.file_name().to_string_lossy().starts_with('.'));
        let part = part.unwrap().path();
        fs::write(part.join("sub/foreign"), "only here").unwrap();
        fs::write(part.join("two"), "y\n").unwrap();
        q.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let op = Op::Unpack { items: vec![a], to: d.clone(), own_folder: false };
    let o = platter::core::ops::run(op, &progress, false);
    assert!(o.cancelled);
    assert_eq!(names(&d), ["a (left over)", "a.rar"], "{}", said(&o));
    let left = d.join("a (left over)");
    assert_eq!(
        (names(&left), names(&left.join("sub"))),
        (vec!["sub".into(), "two".into()], vec!["foreign".to_string()])
    );
    assert_eq!((text(left.join("sub/foreign")), text(left.join("two"))), ("only here".into(), "y\n".into()));
    assert!(o.errors.iter().any(|e| e.0 == left), "it is said where that is: {:?}", o.errors);
}

#[test]
fn unpacking_with_other_programs() {
    let p = Programs::none();
    let d = p.d.path().join("work");
    fs::create_dir(&d).unwrap();
    let a = put(&d.join("-a.rar"), "Rar!\x1a\x07\x01\0");
    let o = unpack(&a, &d, no_questions);
    assert!(said(&o).contains("unrar"), "{}", said(&o));
    assert_eq!(names(&d), ["-a.rar"]);

    // What it leaves behind follows our rules: nothing that leads out, no
    // devices, no rights that make a program more powerful.
    let real = p.d.path().join("outside");
    fs::create_dir(&real).unwrap();
    let make = format!(
        "case $1 in lb) printf 'in/deep/f\\nin/deep/ok\\nin/out\\nin/pipe\\n'; exit;; esac; /bin/mkdir -p in/deep; echo hi >in/deep/f; /bin/chmod 4755 in/deep/f; /bin/ln -s f in/deep/ok; \
         /bin/ln -s '{}' in/out; /usr/bin/mkfifo in/pipe; /bin/chmod 500 in/deep",
        real.display()
    );
    p.add("unrar", &make);
    let o = unpack(&a, &d, no_questions);
    assert_eq!(names(&d), ["-a.rar", "in"], "{}", said(&o));
    assert_eq!(names(&d.join("in")), ["deep"]);
    assert_eq!(text(d.join("in/deep/ok")), "hi\n");
    assert_eq!(fs::metadata(d.join("in/deep/f")).unwrap().permissions().mode() & 0o7777, 0o755);
    assert_eq!(o.errors.len(), 2, "{}", said(&o));
    let called = p.called("unrar");
    assert_eq!(called[called.len() - 2..], ["--", a.to_str().unwrap()]);
    assert!(called.contains(&"-ol-".into()), "no links by unrar itself");
    fs::remove_dir_all(d.join("in")).unwrap();

    // A password: asked for, handed over unseen, never on the command line.
    p.add("unrar", "read -r w; [ \"$w\" = 'geheim ü' ] || exit 11; echo ok >f");
    let mut tries = 0;
    let o = unpack(&a, &d, move |q| match q {
        Question::Password { wrong, .. } => {
            tries += 1;
            assert_eq!(*wrong, tries > 1);
            Reply::Password(if tries == 1 { "no" } else { "geheim ü" }.into())
        }
        q => panic!("{q:?}"),
    });
    assert!(o.errors.is_empty(), "{}", said(&o));
    assert_eq!(text(d.join("f")), "ok\n");
    assert!(!p.called("unrar").iter().any(|w| w.contains("geheim")), "the password is on the command line");
    fs::remove_file(d.join("f")).unwrap();

    // Full, or broken half-way.
    p.add("unrar", &format!("{HALF}; echo 'write error: No space left on device' >&2; exit 5"));
    let o = unpack(&a, &d, no_questions);
    assert!(said(&o).contains("not enough free space"), "{}", said(&o));
    assert_eq!(names(&d), ["-a.rar"]);
    p.add("unrar", "echo x >half; exit 3");
    let o = unpack(&a, &d, no_questions);
    assert!(said(&o).contains("damaged"), "{}", said(&o));

    // The first one knows nothing about it, the next one does.
    let _ = fs::remove_file(d.join("half"));
    p.add("unrar", "exit 10");
    p.add("bsdtar", "echo b >by-bsdtar");
    let o = unpack(&a, &d, no_questions);
    assert!(d.join("by-bsdtar").exists(), "{:?} {}", names(&d), said(&o));
}

/// Both are told what is wanted. If one unpacks more than that, or everything,
/// what was not chosen goes away again.
#[test]
fn single_files_with_other_programs() {
    let p = Programs::none();
    let d = p.d.path().join("work");
    fs::create_dir(&d).unwrap();
    let take = |a: &Path, names: &[&str]| {
        let names = names.iter().map(|n| n.to_string()).collect();
        asked(Op::TakeOut { archive: a.into(), names, to: d.clone() }, no_questions)
    };
    let rar = put(&d.join("a.rar"), "Rar!\x1a\x07\x01\0");
    p.add(
        "unrar",
        "case $1 in lb) printf 'in/f\\nin/g\\nin/up\\nin/pipe\\n'; exit;; esac; /bin/mkdir in; echo f >in/f; echo g >in/g; \
         /bin/touch -d 2020-02-02 in/f in/g; \
         /bin/ln -s f in/up; /bin/touch -h -d 2020-02-02 in/up; /usr/bin/mkfifo in/pipe; /bin/chmod 500 in",
    );
    let o = take(&rar, &["in/f"]);
    assert!(o.errors.is_empty(), "{}", said(&o));
    assert_eq!((names(&d), text(d.join("f"))), (vec!["a.rar".into(), "f".into()], "f\n".into()));
    let called = p.called("unrar");
    assert_eq!(called[called.len() - 3..], ["--", rar.to_str().unwrap(), "in/f"]);
    // Without what the link points to it is left out.
    let o = take(&rar, &["in/up", "in/g"]);
    assert_eq!((names(&d), o.errors.len()), (vec!["a.rar".into(), "f".into(), "g".into()], 1), "{}", said(&o));
    fs::remove_file(d.join("f")).unwrap();
    fs::remove_file(d.join("g")).unwrap();
    fs::remove_file(&rar).unwrap();

    let odd = put(&d.join("a.cab"), "MSCF\0\0\0\0 and so on");
    let list = "Path = @a*\nSize = 2\nPath = in\nFolder = +\nPath = in/b\nSize = 2\nPath = c\nSize = 2\n";
    put(&p.bin.join("list"), list);
    let make = format!(
        "case $1 in l) while read -r l; do echo \"$l\"; done <'{}'; exit;; esac; /bin/mkdir in; echo b >in/b; echo a >'@a*'",
        p.bin.join("list").display()
    );
    p.add("7z", &make);
    let o = take(&odd, &["@a*", "in"]);
    assert!(o.errors.is_empty(), "{}", said(&o));
    assert_eq!(names(&d), ["@a*", "a.cab", "in"]);
    assert_eq!(text(d.join("in/b")), "b\n");
    let called = p.called("7z");
    for want in ["-spd", "-i!@a*", "-i!in"] {
        assert_eq!(called.iter().filter(|c| *c == want).count(), 1, "{want} in {called:?}");
    }
    assert_eq!(called[called.len() - 2..], ["--", odd.to_str().unwrap()]);
}

#[test]
fn another_program_can_be_stopped() {
    let p = Programs::none();
    let d = p.d.path().join("work");
    fs::create_dir(&d).unwrap();
    let a = put(&d.join("a.rar"), "Rar!\x1a\x07\x01\0");
    p.add("unrar", &format!("{HALF}; exec /bin/sleep 60"));
    let progress = std::sync::Arc::new(platter::core::ops::Progress::default());
    let q = progress.clone();
    let (log, start) = (p.log("unrar"), Instant::now());
    std::thread::spawn(move || {
        wait("it to have begun", || log.exists());
        std::thread::sleep(Duration::from_millis(100));
        q.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let op = Op::Unpack { items: vec![a], to: d.clone(), own_folder: false };
    let o = platter::core::ops::run(op, &progress, false);
    assert!(o.cancelled && start.elapsed() < Duration::from_secs(20));
    assert_eq!(names(&d), ["a.rar"]);
}

#[test]
fn names_that_are_no_text_reach_programs_whole() {
    let p = Programs::none();
    let f = p.d.path().join(OsStr::from_bytes(b"caf\xe9"));
    fs::write(&f, "1").unwrap();
    p.add("xdg-open", "exit 0");
    apps::open(&f).unwrap();
    p.called("xdg-open");
    assert!(fs::read(p.log("xdg-open")).unwrap().ends_with(b"caf\xe9\n"));
    // A real shell, to be sure that the stand-ins see what they are given.
    assert!(Command::new("/bin/sh").args(["-c", "exit 0"]).status().unwrap().success());
}

/// Hangs, and so does what it has started. Both note who they are.
const STUCK: &str = "/bin/sleep 97 & echo $! $$ >>\"$0.pids\"; exec /bin/sleep 98";

/// Is everything gone that a stand-in with `STUCK` has started?
fn all_gone(p: &Programs, name: &str) -> bool {
    let said = fs::read_to_string(p.bin.join(format!("{name}.pids"))).unwrap_or_default();
    let ids: Vec<&str> = said.split_whitespace().collect();
    assert!(!ids.is_empty(), "{name} was never started");
    ids.iter().all(|i| {
        // One that nobody has asked about yet is gone as well.
        let stat = fs::read_to_string(format!("/proc/{i}/stat")).unwrap_or_default();
        stat.rsplit_once(") ").is_none_or(|s| s.1.starts_with('Z'))
    })
}

#[test]
fn a_stuck_program_does_not_hold_a_closed_view() {
    let p = Programs::none();
    let a = put(&p.d.path().join("a.rar"), "Rar!\x1a\x07\x01\0");
    p.add("7z", &format!("printf 'Path = first\\nSize = 5\\nPath = second\\n'; {STUCK}"));
    let c = std::sync::Arc::new(list::Contents::default());
    let (tx, rx) = std::sync::mpsc::channel();
    let to = c.clone();
    std::thread::spawn(move || tx.send(list::read(&a, &to, || ())));
    wait("7z is started", || p.bin.join("7z.pids").exists());
    std::thread::sleep(Duration::from_millis(200));
    assert!(rx.try_recv().is_err(), "it has not ended yet");
    c.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let r = rx.recv_timeout(Duration::from_secs(5)).expect("the thread goes on for ever");
    // What was read so far is still there.
    assert_eq!(r, Ok(()));
    assert_eq!(c.items.lock().unwrap().iter().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["first", "second"]);
    wait("all are gone", || all_gone(&p, "7z"));
}

#[test]
fn a_stuck_program_can_be_stopped_with_all_it_started() {
    let p = Programs::none();
    let d = p.d.path().join("work");
    fs::create_dir(&d).unwrap();
    let a = put(&d.join("a.rar"), "Rar!\x1a\x07\x01\0");
    p.add("unrar", &format!("{HALF}; {STUCK}"));
    let progress = std::sync::Arc::new(platter::core::ops::Progress::default());
    let (q, pids) = (progress.clone(), p.bin.join("unrar.pids"));
    std::thread::spawn(move || {
        wait("it to have begun", || pids.exists());
        q.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let start = Instant::now();
    let op = Op::Unpack { items: vec![a.clone()], to: d.clone(), own_folder: false };
    let o = platter::core::ops::run(op, &progress, false);
    assert!(o.cancelled && start.elapsed() < Duration::from_secs(20));
    wait("all are gone", || all_gone(&p, "unrar"));
    assert_eq!(names(&d), ["a.rar"]);
    // One that ends well but leaves something behind that holds on to its
    // messages does not hold the job.
    p.add("unrar", "echo x >whole; /bin/sleep 30 & exit 0");
    let start = Instant::now();
    let o = unpack(&a, &d, |_| unreachable!());
    assert!(start.elapsed() < Duration::from_secs(20), "waited for {:?}", start.elapsed());
    assert_eq!((said(&o).as_str(), names(&d)), ("", vec!["a.rar".into(), "whole".into()]));
}

#[test]
fn a_player_that_is_stuck_is_let_go_at_once() {
    let p = Programs::none();
    let f = put(&p.d.path().join("a.mp4"), "x");
    let film = media::Info { video: Some((64, 32)), fps: 25.0, audio: true, ..Default::default() };
    let wish = || media::Wish { from: 0.0, width: 100, sound: true, again: false };
    // Never a picture.
    p.add("ffmpeg", "echo $$ >>\"$0.pids\"; exec /bin/sleep 98");
    let mut play = media::Player::start(&f, &film, wish(), || ()).unwrap();
    wait("ffmpeg is started", || p.bin.join("ffmpeg.pids").exists());
    let start = Instant::now();
    assert!(play.frame().is_none() && !play.over() && play.wait() > Duration::ZERO);
    assert!(start.elapsed() < Duration::from_millis(100), "asking for a picture has waited");
    let start = Instant::now();
    drop(play);
    assert!(start.elapsed() < Duration::from_millis(500), "closing it took {:?}", start.elapsed());
    wait("it is gone", || all_gone(&p, "ffmpeg"));
    // The same with sound that never comes, and a sound server that is stuck.
    p.add("pacat", "echo $$ >>\"$0.pids\"; exec /bin/sleep 98");
    let music = media::Info { video: None, ..film };
    let play = media::Player::start(&f, &music, wish(), || ()).unwrap();
    wait("pacat is started", || p.bin.join("pacat.pids").exists());
    let start = Instant::now();
    drop(play);
    assert!(start.elapsed() < Duration::from_millis(500), "closing it took {:?}", start.elapsed());
    wait("both are gone", || all_gone(&p, "ffmpeg") && all_gone(&p, "pacat"));
}

#[test]
fn a_stuck_notification_is_stopped() {
    let p = Programs::none();
    p.add("notify-send", STUCK);
    let start = Instant::now();
    apps::notify("Done", "a <b> & c");
    assert!((4..15).contains(&start.elapsed().as_secs()), "{:?}", start.elapsed());
    assert_eq!(p.called("notify-send")[2..], ["--", "Done", "a &lt;b&gt; &amp; c"]);
    wait("all are gone", || all_gone(&p, "notify-send"));
}

/// Takes a bit more than a minute, the time one file gets.
#[test]
fn what_never_answers_about_a_film_is_stopped() {
    let p = Programs::none();
    let f = put(&p.d.path().join("a.mp4"), "x");
    p.add("ffprobe", STUCK).add("ffmpeg", STUCK);
    let start = Instant::now();
    let (g, h) = (f.clone(), f.clone());
    let probe = std::thread::spawn(move || media::probe(&g));
    let still = std::thread::spawn(move || media::still(&h, 100).is_none());
    assert_eq!(probe.join().unwrap(), None);
    assert!(still.join().unwrap());
    let took = start.elapsed();
    assert!((55..90).contains(&took.as_secs()), "{took:?}");
    wait("all are gone", || all_gone(&p, "ffprobe") && all_gone(&p, "ffmpeg"));
}

/// The password goes through a pipe, not on the command line.
#[test]
fn an_encrypted_drive_is_unlocked_and_mounted() {
    let p = Programs::none();
    let secret = Secret("öpen $esame".into());
    let answer = |unlock: &str| {
        p.add(
            "udisksctl",
            &format!(
                "case \"$1\" in unlock) IFS= read -r w; [ \"$w\" = 'öpen $esame' ] || {{ echo \"Error unlocking /dev/x9: \
GDBus.Error:org.freedesktop.UDisks2.Error.Failed: Error unlocking /dev/x9: Failed to activate device: Operation not \
permitted\" >&2; exit 1; }}; {unlock} ;; mount) echo \"Mounted $3 at /media/me/Safe\" ;; esac"
            ),
        );
    };
    let at = Ok(std::path::PathBuf::from("/media/me/Safe"));
    answer("echo 'Unlocked /dev/x9 as /dev/x77.'");
    assert_eq!(drives::unlock("/dev/x9", &secret), at);
    assert!(p.called("udisksctl").ends_with(&["mount", "-b", "/dev/x77"].map(String::from)));
    assert_eq!(drives::unlock("/dev/x9", &Secret("else".into())), Err(NotOpened::Password));
    let last = p.called("udisksctl");
    assert!(last.ends_with(&["unlock", "-b", "/dev/x9", "--key-file", "/dev/stdin"].map(String::from)), "{last:?}");
    assert!(!last.iter().any(|w| w.contains("esame")), "the password is on the command line");
    // The desktop has asked for it as well, and was a moment earlier.
    answer(
        "echo 'Error unlocking /dev/x9: GDBus.Error:org.x.Failed: Device /dev/x9 is already unlocked as /dev/x78' >&2; exit 1",
    );
    assert_eq!(drives::unlock("/dev/x9", &secret), at);
    assert!(p.called("udisksctl").ends_with(&["mount", "-b", "/dev/x78"].map(String::from)));
    answer("echo 'Error: GDBus.Error:org.x.NotAuthorized: Not authorized to perform operation' >&2; exit 1");
    let e = drives::unlock("/dev/x9", &secret).unwrap_err();
    assert_eq!(e, NotOpened::Other("Not authorized to perform operation".into()));
}

/// All of a key file is the key, also a line end and what is no text.
#[test]
fn k10_a_key_file_unlocks_a_drive() {
    let p = Programs::none();
    let got = p.d.path().join("got");
    p.add(
        "udisksctl",
        &format!(
            "case \"$1\" in unlock) /bin/cat >'{}'; echo 'Unlocked /dev/x9 as /dev/x77.' ;; \
             mount) echo \"Mounted $3 at /media/me/Safe\" ;; esac",
            got.display()
        ),
    );
    let key = p.d.path().join("a key");
    // More than goes into a pipe at once.
    for bytes in [b"line\n".to_vec(), vec![0, 255, 10, 13, 0], vec![7; 8 << 20]] {
        fs::write(&key, &bytes).unwrap();
        assert_eq!(drives::unlock_with_file("/dev/x9", &key), Ok("/media/me/Safe".into()));
        assert!(fs::read(&got).unwrap() == bytes, "{} bytes", bytes.len());
    }
    assert!(!p.called("udisksctl").iter().any(|w| w.contains("a key")), "it is on the command line");
    fs::remove_file(&got).unwrap();
    fs::write(p.d.path().join("empty"), "").unwrap();
    fs::File::create(p.d.path().join("huge")).unwrap().set_len((8 << 20) + 1).unwrap();
    for (n, why) in [("empty", "empty"), ("huge", "larger"), (".", "not a file"), ("gone", "")] {
        let r = drives::unlock_with_file("/dev/x9", &p.d.path().join(n));
        assert!(matches!(&r, Err(NotOpened::Other(e)) if e.contains(why)), "{n}: {r:?}");
    }
    assert!(!got.exists(), "something else was tried");
}

/// Some names mean something else to `unrar`, which would unpack everything then.
/// A 7z that knows RAR is asked first for these, and only for these.
#[test]
fn k02_odd_names_in_a_rar_archive_are_for_7z() {
    // All of it, unless it is told a name.
    let rar = "case $1 in lb) printf '*\\none\\n'; exit;; esac; echo all >one; for l; do :; done; \
               [ \"$l\" = one ] || echo all >'*'; /bin/touch -d 2020-02-02 *";
    for (knows, chosen, by) in [(true, "*", "7z"), (true, "one", "unrar"), (false, "*", "unrar")] {
        let p = Programs::none();
        let a = p.d.path().join("a.rar");
        fs::write(&a, b"Rar!\x1a\x07\x01\x00").unwrap();
        let to = p.d.path().join("to");
        fs::create_dir(&to).unwrap();
        let codec = if knows { " 1   D     40305 Rar5" } else { " 0  ED     30101 LZMA" };
        p.add("7z", &format!("case $1 in i) echo '{codec}'; exit;; l) exit 2;; esac; echo 7z >'*'"));
        p.add("unrar", rar);
        let o = platter::core::ops::run(
            Op::TakeOut { archive: a, names: vec![chosen.into()], to: to.clone() },
            &Default::default(),
            false,
        );
        assert!(o.errors.is_empty(), "{knows} {chosen}: {}", said(&o));
        assert_eq!(names(&to), [chosen], "{knows}");
        assert_eq!(text(to.join(chosen)), if by == "7z" { "7z\n" } else { "all\n" }, "{knows} {chosen}");
    }
}

/// Whether an archive becomes suspiciously large shows in the space that is left.
/// What others write to the drive meanwhile is not its fault.
#[test]
fn only_what_is_unpacked_counts_as_large() {
    for inside in [false, true] {
        let p = Programs::none();
        let a = put(&p.d.path().join("a.rar"), "Rar!\x1a\x07\x01\0");
        let (to, other) = (p.d.path().join("to"), p.d.path().join("other"));
        fs::create_dir(&to).unwrap();
        let big = if inside { "big".into() } else { other.display().to_string() };
        p.add(
            "unrar",
            &format!(
                "case $1 in lb) printf 'f\\nbig\\n'; exit;; esac; echo f >f; \
                 /usr/bin/fallocate -l 1500M '{big}' || exit 9; /bin/touch -d 2020-02-02 *; /bin/sleep 0.5"
            ),
        );
        let count = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let n = count.clone();
        let o = asked(Op::Unpack { items: vec![a], to: to.clone(), own_folder: true }, move |q| {
            assert!(matches!(q, platter::core::ops::Question::Huge { .. }), "{q:?}");
            n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            platter::core::ops::Reply::Cancel
        });
        assert_eq!(count.load(std::sync::atomic::Ordering::Relaxed), u32::from(inside), "{}", said(&o));
        if !inside {
            assert!(o.errors.is_empty() && other.exists() && !names(&to).is_empty(), "{}", said(&o));
        }
    }
}

/// Root gets the item that was looked at, and not whatever has its path by then.
#[test]
fn k07_an_item_is_given_to_another_user() {
    use platter::core::{identity::Identity, perms};
    let p = Programs::none();
    let f = put(&p.d.path().join("-x y"), "x");
    let other = put(&p.d.path().join("other"), "x");
    let (id, me) = (Identity::at(&f).unwrap(), rustix::process::geteuid().as_raw());
    if me == 0 {
        return;
    }
    assert!(perms::set_owner(&f, &id, me).unwrap_err().contains("pkexec"));
    // The path leads elsewhere while the password is typed.
    let swap = format!(
        "/bin/rm '{0}'; /bin/ln -s '{1}' '{0}'; /usr/bin/stat -L -c %i /proc/self/fd/0 >'{2}'; exec \"$@\"",
        f.display(),
        other.display(),
        p.d.path().join("which").display()
    );
    let was = fs::metadata(&f).map(|m| std::os::unix::fs::MetadataExt::ino(&m)).unwrap();
    p.add("pkexec", &swap);
    assert_eq!(perms::set_owner(&f, &id, me), Ok(true));
    assert_eq!(text(p.d.path().join("which")).trim(), was.to_string());
    let called = p.called("pkexec");
    assert!(called[0].starts_with('/') && called[1..] == ["--", &me.to_string(), "/proc/self/fd/0"], "{called:?}");
    // And if it did so before, nobody is asked for anything.
    fs::remove_file(p.log("pkexec")).unwrap();
    assert!(perms::set_owner(&f, &id, me).unwrap_err().contains("Something else"));
    assert!(!p.log("pkexec").exists());
    for (code, r) in [(126, Ok(false)), (127, Err("The password was not accepted".to_string()))] {
        p.add("pkexec", &format!("exit {code}"));
        assert_eq!(perms::set_owner(&other, &Identity::at(&other).unwrap(), me), r);
    }
}
