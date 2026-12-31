//! Files that are dragged out of the window, into another program.
//!
//! The library behind the window can only take files, so this speaks XDND, the
//! way of X11 to do that, on a connection of its own. While a button is held the
//! pointer belongs to our window. So the window says when it is let go, and the
//! thread here finds out what is under it and talks to that.
//!
//! Others are only ever offered a copy. What they do with it cannot be seen from
//! here, so no original goes because another program says it has it.
//!
//! On Wayland the desktop does this, once the pointer has left our window, and the
//! connection of the window is used (`ui/wayland.rs`).

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rustix::event::{EventfdFlags, eventfd};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, PropMode};
use x11rb::wrapper::ConnectionExt as _;

use super::clipboard::{Desk, Files, Offer};
use super::wayland::Link;

/// The version of the protocol that is spoken here. All programs of the last
/// twenty years know it.
const VERSION: u32 = 5;
/// How often to look where the pointer is.
const STEP: Duration = Duration::from_millis(16);
/// A program that does not say for so long whether it wants them does not.
const ANSWER: Duration = Duration::from_secs(2);
/// It may ask the user something before it fetches them.
const FETCH: Duration = Duration::from_secs(120);

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        XdndAware,
        XdndProxy,
        XdndSelection,
        XdndEnter,
        XdndPosition,
        XdndStatus,
        XdndLeave,
        XdndDrop,
        XdndFinished,
        XdndTypeList,
        XdndActionCopy,
    }
}

/// What is under the pointer.
const OURS: u8 = 0;
const NOBODY: u8 = 1;
const TAKES: u8 = 2;

struct Drag {
    /// Asks to let go, and where to say if it was over another window.
    orders: Sender<Sender<bool>>,
    wake: Arc<rustix::fd::OwnedFd>,
    under: Arc<AtomicU8>,
}

impl Drag {
    fn poke(&self) {
        let _ = rustix::io::write(&*self.wake, &1u64.to_ne_bytes());
    }
}

/// Offers what is dragged in a window to other programs.
pub struct Source {
    /// The number of our window. `None` if this is not X11.
    window: Option<u32>,
    now: Option<Drag>,
    /// The same for Wayland.
    way: Option<Arc<Link>>,
    /// The desktop has been told.
    given: bool,
    /// The pointer is not over our window. Only needed on Wayland.
    pub beyond: bool,
}

impl Source {
    pub fn of(cc: &eframe::CreationContext<'_>, way: Option<Arc<Link>>) -> Self {
        let window = match cc.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Xlib(h)) => u32::try_from(h.window).ok(),
            Ok(RawWindowHandle::Xcb(h)) => Some(h.window.get()),
            _ => None,
        };
        Self { window, now: None, way, given: false, beyond: false }
    }

    /// The same for a window of X11 with this number.
    pub fn x11(window: u32) -> Self {
        Self { window: Some(window), now: None, way: None, given: false, beyond: false }
    }

    /// These are being dragged. Harmless to repeat.
    pub fn hold(&mut self, items: &[PathBuf]) {
        let whole = |p: &PathBuf| std::path::absolute(p).unwrap_or_else(|_| p.clone());
        let files = || Files { items: items.iter().map(whole).collect(), cut: false };
        if let Some(w) = &self.way {
            if self.beyond && !self.given {
                self.given = true;
                w.drag(files().dragged(), items.len() > 1);
            }
            return;
        }
        let (Some(window), None) = (self.window, &self.now) else { return };
        let Ok(wake) = eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK) else { return };
        let (wake, under, (orders, rx)) = (Arc::new(wake), Arc::new(AtomicU8::new(OURS)), channel());
        let files = files();
        let (w, u) = (wake.clone(), under.clone());
        super::thread("drag-out", move || {
            if carry(window, &files, &rx, &w, &u).is_none() {
                log::info!("the files could not be offered to other programs");
            }
        });
        self.now = Some(Drag { orders, wake, under });
    }

    /// `None` over our own window, otherwise whether the files are wanted there.
    pub fn outside(&self) -> Option<bool> {
        match self.now.as_ref()?.under.load(SeqCst) {
            OURS => None,
            u => Some(u == TAKES),
        }
    }

    /// The button was let go. `true` if that was over another window, so that
    /// nothing in ours may take the files.
    pub fn let_go(&mut self) -> bool {
        if let Some(w) = &self.way {
            // The window has heard of it, so the desktop has not taken them.
            if std::mem::take(&mut self.given) {
                w.let_go();
            }
            return self.beyond;
        }
        let Some(d) = self.now.take() else { return false };
        let (tx, rx) = channel();
        let sent = d.orders.send(tx).is_ok();
        d.poke();
        let outside = d.under.load(SeqCst) != OURS;
        if !sent {
            return outside;
        }
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(outside) => outside,
            // It may still go to the other one. Not to both.
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => true,
            Err(_) => outside,
        }
    }

    /// The desktop has ended it.
    pub fn over(&mut self) {
        self.given = false;
    }

    /// Nothing is dragged any more.
    pub fn cancel(&mut self) {
        if let Some(w) = self.way.as_ref().filter(|_| self.given) {
            self.given = false;
            w.let_go();
        }
        if let Some(Drag { orders, wake, .. }) = self.now.take() {
            // The thread ends when nobody is left to give orders.
            drop(orders);
            let _ = rustix::io::write(&*wake, &1u64.to_ne_bytes());
        }
    }
}

/// A window of another program that knows how to take files.
#[derive(Clone, Copy, PartialEq)]
struct Target {
    window: u32,
    /// Where the messages for it go.
    to: u32,
    version: u32,
}

/// What the pointer is on.
enum Under {
    Ours,
    /// If it can take files, how to tell it.
    Other(Option<Target>),
}

struct Talk<'a> {
    d: &'a Desk,
    a: Atoms,
    ours: u32,
    offer: Offer,
    at: Option<Target>,
    /// It has not answered the last message yet. Until then it gets no other.
    asked: Option<Instant>,
    wanted: bool,
    told: Option<(i16, i16)>,
}

impl Talk<'_> {
    fn number(&self, w: u32, name: Atom, kind: AtomEnum) -> Option<u32> {
        let r = self.d.conn.get_property(false, w, name, kind, 0, 1).ok()?.reply().ok()?;
        r.value32()?.next()
    }

    /// What is under the pointer, and where that is on the screen.
    fn look(&self) -> Option<(Under, (i16, i16))> {
        let c = &self.d.conn;
        let mut w = c.setup().roots.first()?.root;
        let mut found = None;
        let mut at = (0, 0);
        // Windows are inside each other, and frames around those of programs.
        for _ in 0..32 {
            let p = c.query_pointer(w).ok()?.reply().ok()?;
            at = (p.root_x, p.root_y);
            if w == self.ours {
                return Some((Under::Ours, at));
            }
            if found.is_none() {
                found = self.takes(w);
            }
            if p.child == x11rb::NONE {
                break;
            }
            w = p.child;
        }
        Some((Under::Other(found), at))
    }

    fn takes(&self, window: u32) -> Option<Target> {
        let proxy = |w| self.number(w, self.a.XdndProxy, AtomEnum::WINDOW);
        // One that is left over from a program that ended does not name itself.
        let to = proxy(window).filter(|&p| proxy(p) == Some(p)).unwrap_or(window);
        let version = self.number(to, self.a.XdndAware, AtomEnum::ATOM)?.min(VERSION);
        (version >= 3).then_some(Target { window, to, version })
    }

    fn send(&self, t: Target, what: Atom, rest: [u32; 4]) {
        let e = ClientMessageEvent::new(32, t.window, what, [self.d.me, rest[0], rest[1], rest[2], rest[3]]);
        let _ = self.d.conn.send_event(false, t.to, EventMask::NO_EVENT, e);
        let _ = self.d.conn.flush();
    }

    fn leave(&mut self) {
        if let Some(t) = self.at.take() {
            self.send(t, self.a.XdndLeave, [0; 4]);
            // The connection may be closed next. If an answer has come that was
            // not read by then, what was sent last would be lost with it. So see
            // that it has arrived.
            let _ = self.d.conn.sync();
        }
        (self.asked, self.wanted, self.told) = (None, false, None);
    }

    /// Tell whatever is under the pointer now. Says what that is.
    fn step(&mut self) -> Option<u8> {
        let (on, at) = self.look()?;
        let Under::Other(on) = on else {
            self.leave();
            return Some(OURS);
        };
        if on != self.at {
            self.leave();
            self.at = on;
            if let Some(t) = on {
                let first = |k: usize| self.offer.forms.get(k).map_or(0, |f| f.0);
                let more = u32::from(self.offer.forms.len() > 3);
                self.send(t, self.a.XdndEnter, [t.version << 24 | more, first(0), first(1), first(2)]);
            }
        }
        if let Some(t) = self.at
            && self.asked.is_none()
            && self.told != Some(at)
        {
            let place = u32::from(at.0 as u16) << 16 | u32::from(at.1 as u16);
            self.send(t, self.a.XdndPosition, [0, place, self.offer.since, self.a.XdndActionCopy]);
            (self.asked, self.told) = (Some(Instant::now()), Some(at));
        }
        Some(if self.wanted { TAKES } else { NOBODY })
    }

    /// `true` when the other program has fetched everything.
    fn hear(&mut self, e: Event) -> bool {
        match e {
            Event::SelectionRequest(e) => self.d.answer(Some(&self.offer), e),
            Event::ClientMessage(e) if e.format == 32 => {
                let [from, flags, ..] = e.data.as_data32();
                if self.at.is_none_or(|t| t.window != from) {
                    return false;
                }
                if e.type_ == self.a.XdndStatus {
                    (self.asked, self.wanted) = (None, flags & 1 != 0);
                }
                return e.type_ == self.a.XdndFinished;
            }
            _ => {}
        }
        false
    }

    /// Hear what comes until `done`, or until the time is over.
    fn wait(&mut self, long: Duration, done: impl Fn(&Self, bool) -> bool) -> Option<bool> {
        let until = Instant::now() + long;
        while let Some(e) = self.d.next(Some(until), None).ok()? {
            let finished = self.hear(e);
            if done(self, finished) {
                return Some(true);
            }
        }
        Some(false)
    }

    fn drop_it(&mut self) -> Option<()> {
        if self.asked.is_some() {
            self.wait(ANSWER, |t, _| t.asked.is_none())?;
        }
        match self.at.filter(|_| self.wanted && self.asked.is_none()) {
            Some(t) => {
                self.send(t, self.a.XdndDrop, [0, self.offer.since, 0, 0]);
                self.wait(FETCH, |_, finished| finished)?;
            }
            None => self.leave(),
        }
        Some(())
    }
}

/// From the first move until the files are let go and fetched. `None` if the X
/// server does not let us.
fn carry(
    ours: u32,
    files: &Files,
    orders: &Receiver<Sender<bool>>,
    wake: &rustix::fd::OwnedFd,
    under: &AtomicU8,
) -> Option<()> {
    let d = Desk::new()?;
    let a = Atoms::new(&d.conn).ok()?.reply().ok()?;
    let forms: Vec<_> = files.dragged().into_iter().filter_map(|(n, b)| Some((d.atom(n)?, b))).collect();
    let names: Vec<Atom> = forms.iter().map(|f| f.0).collect();
    d.conn.change_property32(PropMode::REPLACE, d.me, a.XdndTypeList, AtomEnum::ATOM, &names).ok()?;
    let since = d.time()?;
    d.conn.set_selection_owner(d.me, a.XdndSelection, since).ok()?.check().ok()?;
    let offer = Offer { selection: a.XdndSelection, forms, since };
    let mut t = Talk { d: &d, a, ours, offer, at: None, asked: None, wanted: false, told: None };
    loop {
        match orders.try_recv() {
            Ok(answer) => {
                // Where it is now counts, not where it was a moment ago.
                let outside = t.step()? != OURS;
                let _ = answer.send(outside);
                return if outside { t.drop_it() } else { Some(()) };
            }
            Err(TryRecvError::Disconnected) => {
                t.leave();
                return Some(());
            }
            Err(TryRecvError::Empty) => {}
        }
        under.store(t.step()?, SeqCst);
        let until = Instant::now() + STEP;
        while let Some(e) = d.next(Some(until), Some(wake)).ok()? {
            t.hear(e);
        }
        let _ = rustix::io::read(wake, &mut [0u8; 8]);
    }
}
