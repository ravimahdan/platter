//! Files that are dragged into another program. The test starts an X server of its
//! own that shows nothing, and is both programs. Without `Xvfb` there is nothing
//! to try it with.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use platter::ui::dragout::Source;
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

struct Screen(Child);

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn screen() -> Option<(Screen, String)> {
    let mut c = Command::new("Xvfb")
        .args(["-displayfd", "1", "-screen", "0", "400x200x24", "-nolisten", "tcp", "-noreset", "-extension", "GLX"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .inspect_err(|e| eprintln!("not tried, there is no Xvfb: {e}"))
        .ok()?;
    let mut line = String::new();
    BufReader::new(c.stdout.take()?).read_line(&mut line).ok()?;
    Some((Screen(c), format!(":{}", line.trim())))
}

/// The other program, with a window that takes files or does not want them.
struct Other {
    c: RustConnection,
    window: u32,
    wants: bool,
    /// What it was told, by name.
    heard: Vec<String>,
    list: Option<String>,
}

impl Other {
    fn atom(&self, n: &str) -> u32 {
        self.c.intern_atom(false, n.as_bytes()).unwrap().reply().unwrap().atom
    }

    fn say(&self, to: u32, what: &str, rest: [u32; 4]) {
        let e = ClientMessageEvent::new(32, to, self.atom(what), [self.window, rest[0], rest[1], rest[2], rest[3]]);
        self.c.send_event(false, to, EventMask::NO_EVENT, e).unwrap();
        self.c.flush().unwrap();
    }

    /// Do what a program does, until `done`.
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(Instant::now() < end, "waited in vain for {what}: {:?}", self.heard);
            let Some(e) = self.c.poll_for_event().unwrap() else {
                std::thread::sleep(Duration::from_millis(2));
                continue;
            };
            match e {
                Event::ClientMessage(e) => {
                    let name = self.c.get_atom_name(e.type_).unwrap().reply().unwrap().name;
                    let name = String::from_utf8(name).unwrap();
                    let [from, _, _, _, action] = e.data.as_data32();
                    if name == "XdndPosition" {
                        assert_eq!(action, self.atom("XdndActionCopy"), "only a copy is offered");
                        self.say(from, "XdndStatus", [u32::from(self.wants), 0, 0, action]);
                    }
                    if name == "XdndDrop" {
                        let (s, t, p) = (self.atom("XdndSelection"), self.atom("text/uri-list"), self.atom("HERE"));
                        self.c.convert_selection(self.window, s, t, p, x11rb::CURRENT_TIME).unwrap();
                        self.c.flush().unwrap();
                    }
                    if self.heard.last() != Some(&name) {
                        self.heard.push(name);
                    }
                }
                Event::SelectionNotify(e) => {
                    let r = self.c.get_property(true, self.window, e.property, AtomEnum::ANY, 0, 10_000).unwrap();
                    self.list = Some(String::from_utf8(r.reply().unwrap().value).unwrap());
                    let source = self.c.get_selection_owner(e.selection).unwrap().reply().unwrap().owner;
                    self.say(source, "XdndFinished", [1, self.atom("XdndActionCopy"), 0, 0]);
                }
                _ => {}
            }
        }
    }

    fn pointer(&self, x: i16, y: i16) {
        let root = self.c.setup().roots[0].root;
        self.c.warp_pointer(x11rb::NONE, root, 0, 0, 0, 0, x, y).unwrap().check().unwrap();
    }
}

fn wait(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !f() {
        assert!(Instant::now() < end, "waited in vain for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn files_go_to_the_window_under_the_pointer() {
    let Some((_screen, name)) = screen() else { return };
    // SAFETY: this is the only test here, and no other thread runs yet.
    unsafe { std::env::set_var("DISPLAY", &name) };
    let (c, _) = x11rb::connect(Some(&name)).unwrap();
    let root = c.setup().roots[0].root;
    let make = |x: i16, w: u16| {
        let id = c.generate_id().unwrap();
        let how = CreateWindowAux::new().override_redirect(1);
        c.create_window(0, id, root, x, 0, w, 100, 0, WindowClass::INPUT_OUTPUT, 0, &how).unwrap().check().unwrap();
        c.map_window(id).unwrap().check().unwrap();
        id
    };
    // Ours is wider, and partly covered by the other one.
    let (ours, window) = (make(0, 200), make(100, 200));
    let mut o = Other { c, window, wants: true, heard: vec![], list: None };
    for w in [ours, window] {
        let aware = o.atom("XdndAware");
        o.c.change_property32(PropMode::REPLACE, w, aware, AtomEnum::ATOM, &[5]).unwrap().check().unwrap();
    }
    let items = [PathBuf::from("/tmp/a b"), PathBuf::from("/tmp/ü")];

    // Out and back in: nothing is given, and ours may take them.
    o.pointer(50, 50);
    let mut s = Source::x11(ours);
    s.hold(&items);
    o.pointer(150, 50);
    o.until("the first question", |o| o.heard.iter().any(|h| h == "XdndPosition"));
    wait("the answer", || s.outside() == Some(true));
    o.pointer(50, 50);
    wait("the way back", || s.outside().is_none());
    assert!(!s.let_go());
    o.until("a goodbye", |o| o.heard.last().unwrap() == "XdndLeave");
    assert_eq!(o.heard, ["XdndEnter", "XdndPosition", "XdndLeave"]);

    // Let go over it, also where our window is below.
    o.heard.clear();
    s.hold(&items);
    o.pointer(150, 50);
    o.until("the question", |o| o.heard.iter().any(|h| h == "XdndPosition"));
    wait("the answer", || s.outside() == Some(true));
    assert!(s.let_go());
    o.until("the files", |o| o.list.is_some());
    assert_eq!(o.list.take().unwrap(), "file:///tmp/a%20b\r\nfile:///tmp/%C3%BC\r\n");

    // One that does not want them gets nothing, and neither does ours below it.
    o.heard.clear();
    o.wants = false;
    s.hold(&items);
    o.until("the question", |o| o.heard.iter().any(|h| h == "XdndPosition"));
    assert_eq!(s.outside(), Some(false));
    assert!(s.let_go());
    o.until("a goodbye", |o| o.heard.last().unwrap() == "XdndLeave");

    // Given up with Escape. Many times, as the answer of the other one can come
    // in the very moment in which the connection is closed.
    o.wants = true;
    for _ in 0..100 {
        o.heard.clear();
        s.hold(&items);
        o.until("the question", |o| o.heard.iter().any(|h| h == "XdndPosition"));
        s.cancel();
        o.until("a goodbye", |o| o.heard.last().unwrap() == "XdndLeave");
        assert!(o.list.is_none() && !s.let_go());
    }
}
