//! Files on the clipboard, in the ways other programs know.
//!
//! The library behind the window only knows text, so files that were copied here
//! would arrive elsewhere as their paths, and nobody could see whether something
//! was copied or cut. X11 lets a program offer the same thing in several forms,
//! and whoever pastes takes the one it likes best. The files themselves never go
//! through here, only where they are.
//!
//! On Wayland there is an extension that lets a program at the clipboard without
//! its window (`ext-data-control` or `wlr-data-control`). KDE and many others have
//! it, GNOME does not. There it goes by way of our window (`ui/wayland.rs`).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, Property, SELECTION_NOTIFY_EVENT,
    SelectionNotifyEvent, SelectionRequestEvent, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::wayland::{Link, MARK};
use crate::core::trash;

/// What GNOME, Cinnamon, MATE and Xfce use. The first line is `copy` or `cut`.
const GNOME: &str = "x-special/gnome-copied-files";
/// What everybody knows. It does not say whether something was cut.
pub(super) const LIST: &str = "text/uri-list";
/// So KDE says that.
const KDE_CUT: &str = "application/x-kde-cutselection";

/// No program may keep us waiting longer than this for its next piece.
const PATIENCE: Duration = Duration::from_secs(3);
/// More than a million files. Whoever sends more than that means no good.
const MOST: usize = 256 << 20;

/// Files that were copied or cut somewhere.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Files {
    pub items: Vec<PathBuf>,
    pub cut: bool,
}

impl Files {
    fn addresses(&self) -> impl Iterator<Item = String> + '_ {
        self.items.iter().map(|p| format!("file://{}", trash::encode(p)))
    }

    /// The forms it is offered in, with the text for everybody else. `way`: on
    /// Wayland, where nobody says who has put something there.
    fn forms(&self, text: &str, way: bool) -> Vec<(&'static str, Vec<u8>)> {
        let how = if self.cut { "cut" } else { "copy" };
        let gnome = std::iter::once(how.to_string()).chain(self.addresses()).collect::<Vec<_>>().join("\n");
        let list: String = self.addresses().map(|a| a + "\r\n").collect();
        let mut all = vec![(GNOME, gnome.into_bytes()), (LIST, list.into_bytes())];
        if self.cut {
            all.push((KDE_CUT, b"1".to_vec()));
        }
        if way {
            all.push((MARK.as_str(), b"1".to_vec()));
        }
        all.extend(["UTF8_STRING", "text/plain;charset=utf-8", "text/plain"].map(|t| (t, text.as_bytes().to_vec())));
        all
    }

    /// The forms for a program that files are dropped on. It only ever gets a
    /// copy, so there is nothing to say about cutting.
    pub(super) fn dragged(&self) -> Vec<(&'static str, Vec<u8>)> {
        let text = self.items.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\n");
        self.forms(&text, false).into_iter().filter(|f| f.0 != GNOME && f.0 != KDE_CUT).collect()
    }

    /// Read what another program has put there.
    pub(super) fn read(gnome: Option<&[u8]>, list: Option<&[u8]>, kde: Option<&[u8]>) -> Option<Self> {
        let (mut cut, mut of) = (kde.is_some_and(|k| k.first() == Some(&b'1')), list);
        if let Some((how, rest)) = gnome.map(|g| {
            let at = g.iter().position(|b| *b == b'\n').unwrap_or(g.len());
            (g[..at].trim_ascii(), &g[at..])
        }) && matches!(how, b"copy" | b"cut")
        {
            (cut, of) = (how == b"cut", Some(rest));
        }
        let text = String::from_utf8_lossy(of?);
        let lines = text.trim_end_matches('\0').lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#'));
        let items: Option<Vec<PathBuf>> = lines.map(local).collect();
        items.filter(|i| !i.is_empty()).map(|items| Self { items, cut })
    }
}

/// The path of an address, if it is one of this computer.
fn local(address: &str) -> Option<PathBuf> {
    let rest = address.strip_prefix("file:")?;
    let path = match rest.strip_prefix("//") {
        Some(r) => &r[r.find('/')?..],
        None => rest,
    };
    let p = trash::decode(path);
    p.is_absolute().then_some(p)
}

x11rb::atom_manager! {
    pub(super) Atoms: AtomsCookie {
        CLIPBOARD,
        CLIPBOARD_MANAGER,
        SAVE_TARGETS,
        TARGETS,
        MULTIPLE,
        TIMESTAMP,
        ATOM_PAIR,
        INCR,
        PLATTER_FILES,
        UTF8_STRING,
    }
}

/// An own connection with a window that nobody sees.
pub(super) struct Desk {
    pub conn: RustConnection,
    pub me: u32,
    pub a: Atoms,
}

impl Desk {
    pub fn new() -> Option<Self> {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let a = Atoms::new(&conn).ok()?.reply().ok()?;
        let me = conn.generate_id().ok()?;
        let root = conn.setup().roots[screen].root;
        let how = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        conn.create_window(0, me, root, -1, -1, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &how).ok()?.check().ok()?;
        Some(Self { conn, me, a })
    }

    pub fn atom(&self, name: &str) -> Option<Atom> {
        Some(self.conn.intern_atom(false, name.as_bytes()).ok()?.reply().ok()?.atom)
    }

    /// The next event, or `None` if there was none for so long, or `wake` became
    /// ready.
    pub fn next(&self, until: Option<Instant>, wake: Option<&rustix::fd::OwnedFd>) -> Result<Option<Event>, ()> {
        loop {
            self.conn.flush().map_err(drop)?;
            if let Some(e) = self.conn.poll_for_event().map_err(drop)? {
                return Ok(Some(e));
            }
            let mut fds = vec![PollFd::new(self.conn.stream(), PollFlags::IN)];
            fds.extend(wake.map(|w| PollFd::new(w, PollFlags::IN)));
            let left = match until.map(|u| u.saturating_duration_since(Instant::now())) {
                Some(Duration::ZERO) => return Ok(None),
                Some(d) => Some(Timespec { tv_sec: d.as_secs() as _, tv_nsec: d.subsec_nanos() as _ }),
                None => None,
            };
            match poll(&mut fds, left.as_ref()) {
                Err(rustix::io::Errno::INTR) => {}
                Err(_) => return Err(()),
                Ok(_) => {
                    if fds.get(1).is_some_and(|w| !w.revents().is_empty()) {
                        return Ok(None);
                    }
                    if fds[0].revents().intersects(PollFlags::HUP | PollFlags::ERR) {
                        return Err(());
                    }
                }
            }
        }
    }

    /// The time of the X server, which it only tells with an event.
    pub fn time(&self) -> Option<u32> {
        self.conn.change_property8(PropMode::APPEND, self.me, self.a.PLATTER_FILES, AtomEnum::STRING, &[]).ok()?;
        let until = Instant::now() + PATIENCE;
        loop {
            match self.next(Some(until), None).ok()?? {
                Event::PropertyNotify(e) if e.window == self.me => return Some(e.time),
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------- taking

    /// What the clipboard holds in this form.
    fn take(&self, form: Atom) -> Option<Vec<u8>> {
        let (c, a) = (&self.conn, &self.a);
        c.delete_property(self.me, a.PLATTER_FILES).ok()?;
        c.convert_selection(self.me, a.CLIPBOARD, form, a.PLATTER_FILES, x11rb::CURRENT_TIME).ok()?;
        let mut until = Instant::now() + PATIENCE;
        loop {
            match self.next(Some(until), None).ok()?? {
                Event::SelectionNotify(e) if e.requestor == self.me && e.target == form => {
                    if e.property == x11rb::NONE {
                        return None;
                    }
                    break;
                }
                _ => {}
            }
        }
        let get = || c.get_property(true, self.me, a.PLATTER_FILES, AtomEnum::ANY, 0, u32::MAX / 4).ok()?.reply().ok();
        let first = get()?;
        if first.type_ != a.INCR {
            return Some(first.value);
        }
        // It comes in pieces: each time one is taken away, the next is put there.
        let mut all = Vec::new();
        until = Instant::now() + PATIENCE;
        loop {
            match self.next(Some(until), None).ok()?? {
                Event::PropertyNotify(e) if e.atom == a.PLATTER_FILES && e.state == Property::NEW_VALUE => {
                    let piece = get()?.value;
                    if piece.is_empty() {
                        return Some(all);
                    }
                    all.extend(piece);
                    if all.len() > MOST {
                        return None;
                    }
                    until = Instant::now() + PATIENCE;
                }
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------ offering

    /// Put what is wanted where it is wanted. `false`: we do not have that.
    fn give(&self, o: &Offer, to: u32, form: Atom, place: Atom) -> bool {
        let (c, a) = (&self.conn, &self.a);
        let sent = if form == a.TARGETS {
            let mut all = vec![a.TARGETS, a.MULTIPLE, a.TIMESTAMP];
            all.extend(o.forms.iter().map(|f| f.0));
            c.change_property32(PropMode::REPLACE, to, place, AtomEnum::ATOM, &all)
        } else if form == a.TIMESTAMP {
            c.change_property32(PropMode::REPLACE, to, place, AtomEnum::INTEGER, &[o.since])
        } else if let Some((_, b)) = o.forms.iter().find(|f| f.0 == form) {
            // More than that does not go through in one piece.
            if b.len() + 64 > c.maximum_request_bytes() {
                return false;
            }
            c.change_property8(PropMode::REPLACE, to, place, form, b)
        } else {
            return false;
        };
        sent.is_ok_and(|s| s.check().is_ok())
    }

    pub fn answer(&self, o: Option<&Offer>, e: SelectionRequestEvent) {
        let (c, a) = (&self.conn, &self.a);
        // Very old programs leave out where they want it.
        let place = if e.property == x11rb::NONE { e.target } else { e.property };
        let done = o.filter(|o| e.selection == o.selection).is_some_and(|o| {
            if e.target != a.MULTIPLE {
                return self.give(o, e.requestor, e.target, place);
            }
            let ask = c.get_property(false, e.requestor, place, a.ATOM_PAIR, 0, 1024).ok().and_then(|r| r.reply().ok());
            let Some(mut pairs) = ask.and_then(|r| Some(r.value32()?.collect::<Vec<_>>())) else { return false };
            for p in pairs.as_chunks_mut::<2>().0 {
                if p[0] == a.MULTIPLE || !self.give(o, e.requestor, p[0], p[1]) {
                    p[1] = x11rb::NONE;
                }
            }
            c.change_property32(PropMode::REPLACE, e.requestor, place, a.ATOM_PAIR, &pairs).is_ok()
        });
        let said = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: e.time,
            requestor: e.requestor,
            selection: e.selection,
            target: e.target,
            property: if done { place } else { x11rb::NONE },
        };
        let _ = c.send_event(false, e.requestor, EventMask::NO_EVENT, said);
        let _ = c.flush();
    }

    /// Ask the desktop to keep what is there, as this program ends.
    fn hand_over(&self, o: &Offer) -> Option<()> {
        let (c, a) = (&self.conn, &self.a);
        if c.get_selection_owner(a.CLIPBOARD_MANAGER).ok()?.reply().ok()?.owner == x11rb::NONE {
            return None;
        }
        let all: Vec<Atom> = o.forms.iter().map(|f| f.0).collect();
        c.change_property32(PropMode::REPLACE, self.me, a.PLATTER_FILES, AtomEnum::ATOM, &all).ok()?;
        c.convert_selection(self.me, a.CLIPBOARD_MANAGER, a.SAVE_TARGETS, a.PLATTER_FILES, x11rb::CURRENT_TIME).ok()?;
        let until = Instant::now() + Duration::from_millis(500);
        loop {
            match self.next(Some(until), None).ok()?? {
                Event::SelectionRequest(e) => self.answer(Some(o), e),
                Event::SelectionNotify(e) if e.selection == a.CLIPBOARD_MANAGER => return Some(()),
                _ => {}
            }
        }
    }
}

/// What we have on the clipboard.
pub(super) struct Offer {
    pub selection: Atom,
    pub forms: Vec<(Atom, Vec<u8>)>,
    pub since: u32,
}

enum Order {
    Offer(Files, String),
    /// Nothing of ours is to be there any more.
    Nothing,
}

/// The files that this program has put on the clipboard of X11.
struct Owner {
    orders: Sender<Order>,
    wake: Arc<rustix::fd::OwnedFd>,
    ours: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Owner {
    fn start() -> Option<Self> {
        let desk = Desk::new()?;
        let wake = Arc::new(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK).ok()?);
        let ours = Arc::new(AtomicBool::new(false));
        let (orders, rx) = channel();
        let (w, o) = (wake.clone(), ours.clone());
        let thread =
            std::thread::Builder::new().name("clipboard".into()).spawn(move || own(&desk, &rx, &w, &o)).ok()?;
        Some(Self { orders, wake, ours, thread: Some(thread) })
    }

    fn tell(&self, o: Order) {
        // From now on, until another program puts something there.
        self.ours.store(matches!(o, Order::Offer(..)), Relaxed);
        let _ = self.orders.send(o);
        self.poke();
    }

    fn poke(&self) {
        let _ = rustix::io::write(&*self.wake, &1u64.to_ne_bytes());
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        // Without anybody to give orders, the thread ends.
        self.orders = channel().0;
        self.poke();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Answer whoever wants to paste what was copied here.
fn own(d: &Desk, orders: &Receiver<Order>, wake: &rustix::fd::OwnedFd, ours: &AtomicBool) {
    use std::sync::mpsc::TryRecvError;
    let mut offer: Option<Offer> = None;
    loop {
        match orders.try_recv() {
            Ok(Order::Offer(f, text)) => {
                let forms = f.forms(&text, false).into_iter().filter_map(|(n, b)| Some((d.atom(n)?, b))).collect();
                let since = d.time().unwrap_or(x11rb::CURRENT_TIME);
                offer = Some(Offer { selection: d.a.CLIPBOARD, forms, since });
                let set = d.conn.set_selection_owner(d.me, d.a.CLIPBOARD, since).is_ok_and(|c| c.check().is_ok());
                let owner = || d.conn.get_selection_owner(d.a.CLIPBOARD).ok()?.reply().ok().map(|r| r.owner);
                if !set || owner() != Some(d.me) {
                    offer = None;
                }
                ours.store(offer.is_some(), Relaxed);
                continue;
            }
            Ok(Order::Nothing) => {
                if let Some(o) = offer.take() {
                    let _ = d.conn.set_selection_owner(x11rb::NONE, d.a.CLIPBOARD, o.since);
                }
                continue;
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                if let Some(o) = &offer {
                    d.hand_over(o);
                }
                return;
            }
        }
        match d.next(None, Some(wake)) {
            Ok(Some(Event::SelectionRequest(e))) => d.answer(offer.as_ref(), e),
            Ok(Some(Event::SelectionClear(e))) if e.selection == d.a.CLIPBOARD => {
                // One that was sent before the last order does not count.
                if offer
                    .as_ref()
                    .is_some_and(|o| e.time == x11rb::CURRENT_TIME || e.time.wrapping_sub(o.since) < 1 << 31)
                {
                    offer = None;
                    ours.store(false, Relaxed);
                }
            }
            Ok(None) => drop(rustix::io::read(wake, &mut [0u8; 8])),
            Ok(_) => {}
            Err(()) => {
                ours.store(false, Relaxed);
                return;
            }
        }
    }
}

/// What the clipboard holds now, whoever has put it there.
fn read_x11() -> Option<Files> {
    let d = Desk::new()?;
    let get = |n: &str| d.take(d.atom(n)?);
    // Asked for one by one, as some programs answer wrongly about what they have.
    let gnome = get(GNOME);
    if let Some(f) = Files::read(gnome.as_deref(), None, None) {
        return Some(f);
    }
    let list = get(LIST)?;
    Files::read(None, Some(&list), get(KDE_CUT).as_deref())
}

fn offer_wayland(f: &Files, text: &str) -> bool {
    use wl_clipboard_rs::copy::{MimeSource, MimeType, Options, Source};
    let all = f.forms(text, true).into_iter().filter(|(n, _)| n.contains('/'));
    let all = all.map(|(n, b)| MimeSource { source: Source::Bytes(b.into()), mime_type: MimeType::Specific(n.into()) });
    match Options::new().copy_multi(all.collect()) {
        Ok(()) => true,
        Err(e) => {
            log::info!("files cannot go to the clipboard without the window: {e}");
            false
        }
    }
}

fn read_wayland(way: Option<&Link>) -> Option<Files> {
    use std::io::Read;
    use wl_clipboard_rs::paste::Error::{MissingProtocol, NoSeats};
    use wl_clipboard_rs::paste::{ClipboardType, MimeType, Seat, get_contents};
    let get = |n: &str| {
        let (pipe, _) = match get_contents(ClipboardType::Regular, Seat::Unspecified, MimeType::Specific(n)) {
            Err(MissingProtocol { .. } | NoSeats) => return way?.take(n, PATIENCE),
            r => r.ok()?,
        };
        crate::core::sync::within(PATIENCE, move || {
            let mut b = Vec::new();
            pipe.take(MOST as u64).read_to_end(&mut b).ok().map(|_| b)
        })?
    };
    if let Some(f) = Files::read(get(GNOME).as_deref(), None, None) {
        return Some(f);
    }
    let list = get(LIST)?;
    Files::read(None, Some(&list), get(KDE_CUT).as_deref())
}

/// The clipboard, as far as files are concerned.
#[derive(Default)]
pub struct Clipboard {
    kind: Kind,
}

#[derive(Default)]
enum Kind {
    /// No desktop, or one that only lets text through.
    #[default]
    Text,
    X11(Owner),
    Wayland(Option<Arc<Link>>),
}

/// Reads the clipboard. It can take a moment, so that is for a thread.
pub type Reader = Box<dyn Fn() -> Option<Files> + Send>;

impl Clipboard {
    /// The one that belongs to this window. Without a window there is none.
    pub fn of(cc: &eframe::CreationContext<'_>, way: Option<Arc<Link>>) -> Self {
        let kind = match cc.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)) => return Self::x11(),
            Ok(RawWindowHandle::Wayland(_)) => Kind::Wayland(way),
            _ => Kind::Text,
        };
        Self { kind }
    }

    /// The one of the X server that `DISPLAY` names.
    pub fn x11() -> Self {
        Self { kind: Owner::start().map_or(Kind::Text, Kind::X11) }
    }

    /// The one of the Wayland session that `WAYLAND_DISPLAY` names.
    pub fn wayland() -> Self {
        Self { kind: Kind::Wayland(None) }
    }

    /// Put files there. `text`: for programs that only know that. `otherwise` is
    /// called with it, from any thread, if only text goes.
    pub fn offer(&self, items: &[PathBuf], cut: bool, text: &str, otherwise: impl FnOnce(String) + Send + 'static) {
        let whole = |p: &PathBuf| std::path::absolute(p).unwrap_or_else(|_| p.clone());
        let f = Files { items: items.iter().map(whole).collect(), cut };
        let text = text.to_string();
        match &self.kind {
            Kind::Text => otherwise(text),
            Kind::X11(o) => o.tell(Order::Offer(f, text)),
            Kind::Wayland(way) => {
                let way = way.clone();
                if let Some(w) = &way {
                    w.soon();
                }
                super::thread("clipboard", move || {
                    if offer_wayland(&f, &text) || way.as_ref().is_some_and(|w| w.offer(f.forms(&text, true))) {
                        return;
                    }
                    if let Some(w) = way {
                        w.unknown();
                    }
                    otherwise(text);
                });
            }
        }
    }

    /// Take our files away again, if they are still there.
    pub fn clear(&self) {
        if let Kind::X11(o) = &self.kind
            && self.ours() == Some(true)
        {
            o.tell(Order::Nothing);
        }
    }

    /// Is what we have put there still there? `None` if nobody can say.
    pub fn ours(&self) -> Option<bool> {
        match &self.kind {
            Kind::X11(o) => Some(o.ours.load(Relaxed)),
            Kind::Wayland(way) => way.as_ref()?.ours(),
            Kind::Text => None,
        }
    }

    pub fn reader(&self) -> Option<Reader> {
        match &self.kind {
            Kind::Text => None,
            Kind::X11(_) => Some(Box::new(read_x11)),
            Kind::Wayland(way) => {
                let way = way.clone();
                Some(Box::new(move || read_wayland(way.as_deref())))
            }
        }
    }
}
