//! Files on the clipboard, between two programs. Each test starts an X server of
//! its own that shows nothing, so the clipboard of whoever runs this is not
//! touched. Without `Xvfb` there is nothing to try it with.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use platter::ui::clipboard::{Clipboard, Files};

/// `DISPLAY` is one for the whole process.
static ONE: Mutex<()> = Mutex::new(());

struct Screen(Child, String);

impl Screen {
    fn new() -> Option<Self> {
        let mut c = Command::new("Xvfb")
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "200x200x24",
                "-nolisten",
                "tcp",
                "-noreset",
                "-extension",
                "GLX",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .inspect_err(|e| eprintln!("not tried, there is no Xvfb: {e}"))
            .ok()?;
        let mut line = String::new();
        BufReader::new(c.stdout.take()?).read_line(&mut line).ok()?;
        let name = format!(":{}", line.trim());
        // SAFETY: only one test at a time gets here, and none has other threads
        // that read the environment.
        unsafe { std::env::set_var("DISPLAY", &name) };
        Some(Self(c, name))
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn no_text(t: String) {
    panic!("only text was put there: {t}");
}

fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "waited in vain for: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn offered(c: &Clipboard, items: &[&str], cut: bool) -> Files {
    let items: Vec<PathBuf> = items.iter().map(PathBuf::from).collect();
    c.offer(&items, cut, "some text", no_text);
    let f = Files { items, cut };
    let r = c.reader().unwrap();
    until("the files", || r().as_ref() == Some(&f));
    f
}

/// What a program gets that asks for this form.
fn xclip(form: &str) -> Option<String> {
    let o = Command::new("xclip").args(["-selection", "clipboard", "-o", "-t", form]).output().ok()?;
    o.status.success().then(|| String::from_utf8(o.stdout).unwrap())
}

fn put(form: &str, text: &[u8]) -> bool {
    let mut c = Command::new("xclip");
    c.args(["-selection", "clipboard", "-i", "-t", form]).stdin(Stdio::piped()).stdout(Stdio::null());
    let Ok(mut c) = c.spawn() else { return false };
    c.stdin.take().unwrap().write_all(text).unwrap();
    c.wait().unwrap().success()
}

#[test]
fn files_go_from_one_program_to_another() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(_x) = Screen::new() else { return };
    let (a, b) = (Clipboard::x11(), Clipboard::x11());
    assert_eq!((a.ours(), a.reader().unwrap()()), (Some(false), None));
    offered(&a, &["/tmp/a file", "/tmp/50% ünd #1\nnext"], false);
    assert_eq!((a.ours(), b.ours()), (Some(true), Some(false)));
    offered(&a, &["/tmp/c"], true);
    // The other one takes it over, and the first one notices.
    offered(&b, &["/tmp/d"], true);
    until("the loss", || a.ours() == Some(false));
    assert_eq!(b.ours(), Some(true));
    // What is not ours any more cannot be taken away.
    a.clear();
    assert!(a.reader().unwrap()().is_some());
    b.clear();
    until("nothing", || b.reader().unwrap()().is_none());
    assert_eq!(b.ours(), Some(false));
}

/// The forms, as another program sees and sends them.
#[test]
fn other_programs_understand_it() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(_x) = Screen::new() else { return };
    let a = Clipboard::x11();
    let r = a.reader().unwrap();
    offered(&a, &["/tmp/a b", "/tmp/ü"], true);
    let Some(gnome) = xclip("x-special/gnome-copied-files") else { return eprintln!("not tried, there is no xclip") };
    assert_eq!(gnome, "cut\nfile:///tmp/a%20b\nfile:///tmp/%C3%BC");
    assert_eq!(xclip("text/uri-list").unwrap(), "file:///tmp/a%20b\r\nfile:///tmp/%C3%BC\r\n");
    assert_eq!(xclip("application/x-kde-cutselection").unwrap(), "1");
    assert_eq!(xclip("UTF8_STRING").unwrap(), "some text");
    let all = xclip("TARGETS").unwrap();
    assert!(all.contains("text/uri-list") && all.contains("x-special/gnome-copied-files"), "{all}");
    assert!(xclip("image/png").is_none());
    let one = |cut| Some(Files { items: vec!["/tmp/a b".into()], cut });
    for (form, text, is) in [
        ("x-special/gnome-copied-files", "cut\nfile:///tmp/a%20b", one(true)),
        ("x-special/gnome-copied-files", "copy\nfile:///tmp/a%20b\n\0", one(false)),
        ("x-special/gnome-copied-files", "copy", None),
        ("text/uri-list", "# a note\r\nfile://localhost/tmp/a%20b\r\n", one(false)),
        ("text/uri-list", "file:/tmp/a%20b", one(false)),
        // Nothing that is somewhere else, and nothing by half.
        ("text/uri-list", "file:///tmp/a%20b\r\nhttps://example.org/x\r\n", None),
        ("text/uri-list", "file://relative", None),
        ("UTF8_STRING", "/tmp/a b", None),
    ] {
        assert!(put(form, text.as_bytes()));
        until(&format!("{form} {text:?}"), || r() == is);
        until("the loss", || a.ours() == Some(false));
    }
    // So much that it comes in pieces.
    let many: Vec<String> = (0..60_000).map(|k| format!("/tmp/a rather long name of a file {k}")).collect();
    let list: String = many.iter().map(|p| format!("file://{}\r\n", p.replace(' ', "%20"))).collect();
    assert!(put("text/uri-list", list.as_bytes()));
    until("all of them", || {
        r().is_some_and(|f| f.items.len() == 60_000 && f.items[59_999] == Path::new(&many[59_999]))
    });
    // And the other way.
    let all: Vec<PathBuf> = many.iter().map(PathBuf::from).collect();
    a.offer(&all, false, "text", no_text);
    until("all of ours", || r().is_some_and(|f| f.items.len() == 60_000));
}

/// A desktop keeps what is on the clipboard when the program ends that has put
/// it there, if it is asked to.
#[test]
fn it_is_handed_over_at_the_end() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(x) = Screen::new() else { return };
    let Ok(mut desk) = Command::new("python3").args(["-c", KEEPER]).stdout(Stdio::piped()).env("DISPLAY", &x.1).spawn()
    else {
        return eprintln!("not tried, there is no python3");
    };
    let mut out = desk.stdout.take().unwrap();
    let mut b = [0u8; 6];
    if out.read_exact(&mut b).is_err() {
        let _ = desk.wait();
        return eprintln!("not tried, Python has no Xlib");
    }
    let a = Clipboard::x11();
    offered(&a, &["/tmp/a"], true);
    drop(a);
    let mut said = String::new();
    out.read_to_string(&mut said).unwrap();
    desk.wait().unwrap();
    assert!(said.contains("cut\nfile:///tmp/a") && said.contains("some text"), "{said}");
}

/// A program that does what the clipboard manager of GNOME and Cinnamon does: it
/// asks for everything at once.
const KEEPER: &str = r#"
import sys
from Xlib import X, Xatom, display
from Xlib.protocol import event
d = display.Display(); s = d.screen()
w = s.root.create_window(0, 0, 1, 1, 0, s.root_depth, event_mask=X.PropertyChangeMask)
A = d.intern_atom
w.set_selection_owner(A('CLIPBOARD_MANAGER'), X.CurrentTime); d.sync()
print('ready', flush=True)
while True:
    e = d.next_event()
    if e.type != X.SelectionRequest: continue
    want = list(e.requestor.get_full_property(e.property, Xatom.ATOM).value)
    pairs = []
    for t in want: pairs += [t, A('P%d' % t)]
    w.change_property(A('ALL'), A('ATOM_PAIR'), 32, pairs)
    w.convert_selection(A('CLIPBOARD'), A('MULTIPLE'), A('ALL'), X.CurrentTime); d.sync()
    while True:
        n = d.next_event()
        if n.type == X.SelectionNotify: break
    for t in want:
        v = w.get_full_property(A('P%d' % t), X.AnyPropertyType)
        print(d.get_atom_name(t), bytes(v.value).decode() if v else None)
    e.requestor.send_event(event.SelectionNotify(time=e.time, requestor=e.requestor, selection=e.selection, target=e.target, property=e.property)); d.sync()
    break
"#;

/// The same in a Wayland session. It must be one that was made for this, as its
/// clipboard is used: `PLATTER_WAYLAND=1 cargo test --test clipboard -- --ignored`.
#[test]
#[ignore = "needs a Wayland session of its own"]
fn files_go_from_one_program_to_another_on_wayland() {
    if std::env::var_os("PLATTER_WAYLAND").is_none() || std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return eprintln!("not tried, there is no session for it");
    }
    let a = Clipboard::wayland();
    offered(&a, &["/tmp/a file", "/tmp/50% ünd #1\nnext"], false);
    offered(&a, &["/tmp/c"], true);
    assert_eq!(a.ours(), None);
    let paste = |form: &str| {
        let o = Command::new("wl-paste").args(["-n", "-t", form]).output().unwrap();
        String::from_utf8(o.stdout).unwrap()
    };
    assert_eq!(paste("x-special/gnome-copied-files"), "cut\nfile:///tmp/c");
    assert_eq!(paste("text/uri-list"), "file:///tmp/c\r\n");
    assert_eq!(paste("application/x-kde-cutselection"), "1");
    assert_eq!(paste("text/plain;charset=utf-8"), "some text");
    let mut c = Command::new("wl-copy").args(["-t", "text/uri-list"]).stdin(Stdio::piped()).spawn().unwrap();
    c.stdin.take().unwrap().write_all(b"file:///tmp/a%20b\r\n").unwrap();
    c.wait().unwrap();
    let r = a.reader().unwrap();
    until("the other one", || r() == Some(Files { items: vec!["/tmp/a b".into()], cut: false }));
}
