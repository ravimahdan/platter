//! What the window library cannot do on Wayland: files that are dragged out of
//! the window or dropped into it, files on the clipboard, and coming to the front.
//!
//! On Wayland only the program whose window has the pointer or the keyboard may do
//! these things, and it has to name the click or the key that was the reason. So
//! this uses the connection of our own window, with a queue of its own beside that
//! of the window library. That is also how text gets to the clipboard there.
//!
//! A mistake in what is said here ends the whole connection, and with it the
//! window. So every request is only made where the protocol allows it.
//!
//! While files are dragged within the window, nothing of this is needed. Once the
//! pointer leaves it, the desktop takes over the drag. The window then hears no
//! more of the pointer, not even that the button was let go, so that is told from
//! here ([`News`]).

use std::os::fd::{AsFd, OwnedFd};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use rustix::event::{EventfdFlags, PollFd, PollFlags, eventfd, poll};
use wayland_client::backend::{Backend, ObjectId, WaylandError};
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer::WlBuffer,
    wl_compositor::WlCompositor,
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::{DndAction, WlDataDeviceManager},
    wl_data_offer::{self, WlDataOffer},
    wl_data_source::{self, WlDataSource},
    wl_keyboard::{self, WlKeyboard},
    wl_pointer::{self, ButtonState, WlPointer},
    wl_registry::{self, WlRegistry},
    wl_seat::{self, Capability, WlSeat},
    wl_shm::{self, WlShm},
    wl_shm_pool::WlShmPool,
    wl_surface::{self, WlSurface},
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;
use winit::event_loop::{EventLoop, OwnedDisplayHandle};

use super::clipboard::{Files, LIST};
use crate::core::sync::{lock, within};

/// A form that something is offered in, and what it is then.
pub(super) type Forms = Vec<(&'static str, Vec<u8>)>;

/// A form that only this Platter offers, so that it knows its own files again.
pub(super) static MARK: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    use std::hash::{BuildHasher, Hasher};
    let chance = std::collections::hash_map::RandomState::new().build_hasher().finish();
    format!("application/x-platter-{chance:016x}")
});

/// Whose files are on the clipboard. Nobody can say.
const UNKNOWN: u8 = 0;
/// Ours are on the way there. What was there before may still show up.
const SOON: u8 = 1;
const OURS: u8 = 2;
const OTHERS: u8 = 3;

/// The left button.
const LEFT: u32 = 0x110;
/// So long the desktop may take to bring the window to the front.
const FRONT: Duration = Duration::from_millis(250);
/// Another program may have to fetch the files first.
const FETCH: Duration = Duration::from_secs(60);
/// More than a million files.
const MOST: u64 = 256 << 20;

/// What the window has to know. Places are counted from its corner, before it is
/// made larger or smaller.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// Our own files are dragged over our window again.
    Back(f32, f32),
    /// They have left it once more.
    Away,
    /// They were let go in our window.
    Here(f32, f32),
    /// They were let go elsewhere, or not at all.
    Ended,
    /// Another program has given us these.
    Dropped(Vec<PathBuf>),
}

enum Order {
    /// This is our window.
    Window(WlSurface),
    /// Put this on the clipboard.
    Offer(Forms, Sender<bool>),
    /// Read this form from the clipboard.
    Take(String, Sender<Option<OwnedFd>>),
    /// The pointer has left the window with these files.
    Drag(Forms, bool),
    /// The button was let go before the desktop took over.
    LetGo,
    /// What was dropped here has been read.
    Fetched(Over, Vec<PathBuf>),
    /// Come to the front. With what the desktop has given to whoever asks.
    Front(String, Sender<bool>),
    End,
}

/// The way to the thread that speaks with the desktop.
pub struct Link {
    orders: Sender<Order>,
    wake: Arc<OwnedFd>,
    news: Arc<Mutex<Vec<News>>>,
    whose: Arc<AtomicU8>,
    paint: Arc<OnceLock<eframe::egui::Context>>,
    thread: Mutex<Option<std::thread::JoinHandle<()>>>,
    conn: Connection,
    /// As long as somebody has this, the connection of the window library stays.
    /// So it has to go last.
    _display: OwnedDisplayHandle,
}

impl Link {
    /// `None` if this is not Wayland. Has to come before the window, as KDE tells
    /// only the first in a program that asks what is dragged over it.
    pub fn of(from: &EventLoop<eframe::UserEvent>) -> Option<Arc<Self>> {
        let display = from.owned_display_handle();
        let Ok(RawDisplayHandle::Wayland(d)) = display.display_handle().map(|h| h.as_raw()) else { return None };
        // SAFETY: the connection is there now. All that use it, which are the
        // thread and what is returned here, hold on to `display` for longer.
        let conn = Connection::from_backend(unsafe { Backend::from_foreign_display(d.display.as_ptr().cast()) });
        let wake = Arc::new(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK).ok()?);
        let news = Arc::new(Mutex::new(Vec::new()));
        let whose = Arc::new(AtomicU8::new(UNKNOWN));
        let paint = Arc::new(OnceLock::new());
        let (orders, rx) = channel();
        let tell = Tell { news: news.clone(), whose: whose.clone(), paint: paint.clone() };
        let back = (orders.clone(), wake.clone());
        let (mut state, mut queue) = match begin(&conn, back, tell) {
            Ok(b) => b,
            Err(e) => {
                log::warn!("files cannot go to other programs: {e}");
                return None;
            }
        };
        let (c, held) = (conn.clone(), display.clone());
        let run = move || {
            if let Err(e) = speak(&c, &mut state, &mut queue, &rx) {
                log::warn!("files cannot go to other programs any more: {e}");
            }
            drop((state, queue, c));
            drop(held);
        };
        let thread = std::thread::Builder::new().name("wayland".into()).spawn(run).ok()?;
        let thread = Mutex::new(Some(thread));
        Some(Arc::new(Self { orders, wake, news, whose, paint, thread, conn, _display: display }))
    }

    /// The window is there. From now on until [`Self::end`].
    pub(super) fn window(&self, cc: &eframe::CreationContext<'_>) {
        let _ = self.paint.set(cc.egui_ctx.clone());
        let Ok(RawWindowHandle::Wayland(w)) = cc.window_handle().map(|h| h.as_raw()) else { return };
        // SAFETY: the window belongs to the window library and is there now. It
        // stays until after `end`, which waits for the thread.
        let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), w.surface.as_ptr().cast()) };
        if let Ok(surface) = id.and_then(|id| WlSurface::from_id(&self.conn, id)) {
            self.tell(Order::Window(surface));
        }
    }

    fn tell(&self, o: Order) {
        let _ = self.orders.send(o);
        poke(&self.wake);
    }

    fn ask<T>(&self, long: Duration, o: impl FnOnce(Sender<T>) -> Order) -> Option<T> {
        let (tx, rx) = channel();
        self.tell(o(tx));
        rx.recv_timeout(long).ok()
    }

    /// What has happened since the last time.
    pub fn news(&self) -> Vec<News> {
        std::mem::take(&mut *lock(&self.news))
    }

    /// Files of ours are about to go to the clipboard.
    pub(super) fn soon(&self) {
        self.whose.store(SOON, SeqCst);
    }

    /// Only text has gone there, which looks the same from everybody.
    pub(super) fn unknown(&self) {
        self.whose.store(UNKNOWN, SeqCst);
    }

    /// Are our files on the clipboard? `None` if nobody can say.
    pub(super) fn ours(&self) -> Option<bool> {
        match self.whose.load(SeqCst) {
            UNKNOWN => None,
            w => Some(w != OTHERS),
        }
    }

    /// Put files on the clipboard. `false` if the desktop does not let us.
    pub(super) fn offer(&self, forms: Forms) -> bool {
        self.ask(Duration::from_secs(2), |tx| Order::Offer(forms, tx)) == Some(true)
    }

    /// What is on the clipboard in this form. Can take a moment.
    pub(super) fn take(&self, form: &str, long: Duration) -> Option<Vec<u8>> {
        let from = self.ask(Duration::from_secs(2), |tx| Order::Take(form.into(), tx))??;
        within(long, move || read(from))?
    }

    pub(super) fn drag(&self, forms: Forms, many: bool) {
        self.tell(Order::Drag(forms, many));
    }

    pub(super) fn let_go(&self) {
        self.tell(Order::LetGo);
    }

    /// Bring our window to the front. `false` if the desktop does not do it.
    pub fn front(&self, token: &str) -> bool {
        self.ask(FRONT, |tx| Order::Front(token.into(), tx)) == Some(true)
    }

    /// For when the window is about to go.
    pub fn end(&self) {
        self.tell(Order::End);
        if let Some(t) = lock(&self.thread).take() {
            let _ = t.join();
        }
    }
}

fn poke(wake: &OwnedFd) {
    let _ = rustix::io::write(wake, &1u64.to_ne_bytes());
}

fn read(from: OwnedFd) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut b = Vec::new();
    std::fs::File::from(from).take(MOST).read_to_end(&mut b).ok()?;
    Some(b)
}

struct Tell {
    news: Arc<Mutex<Vec<News>>>,
    whose: Arc<AtomicU8>,
    paint: Arc<OnceLock<eframe::egui::Context>>,
}

impl Tell {
    /// Something is on the clipboard now, and it is ours or not.
    fn found(&self, ours: bool) {
        let _ = self.whose.fetch_update(SeqCst, SeqCst, |was| match (was, ours) {
            (UNKNOWN, _) | (SOON, false) => None,
            (_, true) => Some(OURS),
            (_, false) => Some(OTHERS),
        });
    }

    fn say(&self, n: News) {
        let mut all = lock(&self.news);
        // Only where it is now matters, not the way there.
        if let (Some(News::Back(..)), News::Back(..)) = (all.last(), &n) {
            all.pop();
        }
        all.push(n);
        drop(all);
        if let Some(p) = self.paint.get() {
            p.request_repaint();
        }
    }
}

/// Where the desktop says what is dragged over our window.
///
/// It may say it to only one in a program that has asked to be told. The clipboard
/// for text that comes with a window asks as well, and does nothing with it. KDE
/// tells the first that has asked, GNOME the last, Sway all of them. So we ask
/// before there is a window, and again when there is one.
///
/// For GNOME, whoever asks while the window has the keyboard comes after all that
/// have asked before. So the second time is just before that, and once more when
/// it has gone, in case the clipboard for text was slow.
struct Ears {
    first: Option<WlDataDevice>,
    last: Option<WlDataDevice>,
    /// `last` may not be the last.
    unsure: bool,
}

/// A mouse and a keyboard that belong together.
struct Seat {
    name: u32,
    seat: WlSeat,
    pointer: Option<WlPointer>,
    keyboard: Option<WlKeyboard>,
    ears: Ears,
    /// The left button is held, and was pressed in our window.
    press: Option<u32>,
    pointed: bool,
    /// The last key or click.
    last: Option<u32>,
    clipboard: Option<WlDataOffer>,
}

/// What we are dragging, from when the pointer has left the window.
struct Drag {
    source: WlDataSource,
    picture: Option<(WlSurface, WlBuffer)>,
}

/// Something that is dragged over our window.
struct Over {
    offer: WlDataOffer,
    /// The same once more, if the desktop has told both of our [`Ears`].
    twin: Option<WlDataOffer>,
    at: (f32, f32),
    ours: bool,
    files: bool,
}

impl Over {
    /// It has gone away, or was dropped and, with `taken`, also read.
    fn end(self, taken: bool) {
        // The other way round, some desktops would take it for given up.
        if taken && self.offer.version() >= 3 && known(&self.offer).copy {
            self.offer.finish();
        }
        self.offer.destroy();
        if let Some(t) = self.twin {
            t.destroy();
        }
    }
}

/// What is known of something on offer.
#[derive(Default)]
struct Known {
    forms: Vec<String>,
    /// The desktop has settled on a copy. Only then may we say that it is done.
    copy: bool,
}

struct State {
    /// Our window, once it is there.
    surface: Option<WlSurface>,
    manager: Option<WlDataDeviceManager>,
    compositor: Option<WlCompositor>,
    shm: Option<WlShm>,
    activation: Option<XdgActivationV1>,
    seats: Vec<Seat>,
    focused: bool,
    /// Who waits for this window to come to the front.
    front: Option<Sender<bool>>,
    /// What we have on the clipboard.
    given: Option<WlDataSource>,
    drag: Option<Drag>,
    over: Option<Over>,
    back: (Sender<Order>, Arc<OwnedFd>),
    tell: Tell,
}

type Shared = Arc<Mutex<Known>>;

type Fails = Box<dyn std::error::Error>;

/// Ask to be told of everything.
fn begin(
    conn: &Connection,
    back: (Sender<Order>, Arc<OwnedFd>),
    tell: Tell,
) -> Result<(State, EventQueue<State>), Fails> {
    let (globals, queue): (GlobalList, EventQueue<State>) = registry_queue_init(conn)?;
    let qh = queue.handle();
    let mut s = State {
        surface: None,
        manager: globals.bind(&qh, 1..=3, ()).ok(),
        // Before 5, what a picture is shown with says where it is.
        compositor: globals.bind(&qh, 4..=4, ()).ok(),
        shm: globals.bind(&qh, 1..=1, ()).ok(),
        activation: globals.bind(&qh, 1..=1, ()).ok(),
        seats: vec![],
        focused: false,
        front: None,
        given: None,
        drag: None,
        over: None,
        back,
        tell,
    };
    let seats = globals.contents().with_list(|l| {
        let all = l.iter().filter(|g| g.interface == WlSeat::interface().name);
        all.map(|g| (g.name, g.version)).collect::<Vec<_>>()
    });
    for (name, version) in seats {
        s.new_seat(globals.registry(), name, version, &qh);
    }
    Ok((s, queue))
}

fn speak(
    conn: &Connection,
    s: &mut State,
    queue: &mut EventQueue<State>,
    orders: &Receiver<Order>,
) -> Result<(), Fails> {
    let (qh, wake) = (queue.handle(), s.back.1.clone());
    loop {
        // What has come first: the click must be known before what follows from it.
        queue.dispatch_pending(s)?;
        loop {
            match orders.try_recv() {
                Ok(Order::End) | Err(TryRecvError::Disconnected) => {
                    s.end();
                    let _ = conn.flush();
                    return Ok(());
                }
                Ok(o) => s.follow(o, &qh),
                Err(TryRecvError::Empty) => break,
            }
        }
        let mut busy = false;
        match conn.flush() {
            Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => busy = true,
            r => r?,
        }
        // `None`: something has come meanwhile.
        let Some(guard) = queue.prepare_read() else { continue };
        let want = if busy { PollFlags::IN | PollFlags::OUT } else { PollFlags::IN };
        let (there, woken) = {
            let fd = guard.connection_fd();
            let mut fds = [PollFd::from_borrowed_fd(fd, want), PollFd::new(&*wake, PollFlags::IN)];
            match poll(&mut fds, None) {
                Err(rustix::io::Errno::INTR) => (false, false),
                r => {
                    r?;
                    (fds[0].revents().intersects(!PollFlags::OUT), !fds[1].revents().is_empty())
                }
            }
        };
        if there {
            match guard.read() {
                Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                r => drop(r?),
            }
        } else {
            drop(guard); // Or the window library would wait for us to read.
        }
        if woken {
            let _ = rustix::io::read(&*wake, &mut [0u8; 8]);
        }
    }
}

impl State {
    fn new_seat(&mut self, registry: &WlRegistry, name: u32, version: u32, qh: &QueueHandle<Self>) {
        let seat: WlSeat = registry.bind(name, version.min(5), qh, ());
        let first = self.manager.as_ref().map(|m| m.get_data_device(&seat, qh, ()));
        self.seats.push(Seat {
            name,
            seat,
            pointer: None,
            keyboard: None,
            ears: Ears { first, last: None, unsure: true },
            press: None,
            pointed: false,
            last: None,
            clipboard: None,
        });
    }

    fn follow(&mut self, o: Order, qh: &QueueHandle<Self>) {
        match o {
            Order::Window(w) => {
                self.surface = Some(w);
                self.seats.iter_mut().for_each(|s| s.ask_again(self.manager.as_ref(), qh));
            }
            Order::Offer(forms, answer) => drop(answer.send(self.offer(forms, qh))),
            Order::Take(form, answer) => drop(answer.send(self.take(form))),
            Order::Drag(forms, many) => {
                if self.start(forms, many, qh).is_none() {
                    // Nothing has changed: the window still has the pointer.
                    log::info!("the desktop cannot take over what is dragged");
                }
            }
            Order::LetGo => self.forget_drag(true),
            Order::Fetched(over, files) => {
                over.end(true);
                if !files.is_empty() {
                    self.tell.say(News::Dropped(files));
                }
            }
            Order::Front(token, answer) => {
                if self.focused {
                    let _ = answer.send(true);
                } else if let (Some(a), Some(w)) = (&self.activation, &self.surface) {
                    a.activate(token, w);
                    // Whether that has worked shows when the keyboard comes.
                    self.front = Some(answer);
                } else {
                    let _ = answer.send(false);
                }
            }
            Order::End => {}
        }
    }

    // ----------------------------------------------------------- clipboard

    fn offer(&mut self, forms: Forms, qh: &QueueHandle<Self>) -> bool {
        let Some(m) = &self.manager else { return false };
        // Only the window that is in use may do that.
        let seat = self.seats.iter().find(|s| s.last.is_some() && s.keyboard.is_some()).filter(|_| self.focused);
        let Some((device, last)) = seat.and_then(|s| Some((s.ears.first.as_ref()?, s.last?))) else { return false };
        let source = source(m, forms, qh);
        device.set_selection(Some(&source), last);
        // The old one is told that it is over, and goes then.
        self.given = Some(source);
        true
    }

    fn take(&self, form: String) -> Option<OwnedFd> {
        let offer = self.seats.iter().find_map(|s| s.clipboard.as_ref())?;
        known(offer).forms.contains(&form).then(|| receive(offer, form))?
    }

    // ------------------------------------------------------------ dragging

    fn start(&mut self, forms: Forms, many: bool, qh: &QueueHandle<Self>) -> Option<()> {
        self.forget_drag(true);
        let (m, window) = (self.manager.as_ref()?, self.surface.as_ref()?);
        let seat = self.seats.iter_mut().find(|s| s.press.is_some())?;
        let device = seat.ears.first.as_ref()?;
        let press = seat.press.take()?;
        let picture = picture(self.compositor.as_ref()?, self.shm.as_ref()?, many, qh);
        let source = source(m, forms, qh);
        if source.version() >= 3 {
            source.set_actions(DndAction::Copy);
        }
        device.start_drag(Some(&source), window, picture.as_ref().map(|p| &p.0), press);
        self.drag = Some(Drag { source, picture });
        self.show_picture(true);
        Some(())
    }

    /// Within our window, that has its own picture.
    fn show_picture(&self, yes: bool) {
        if let Some((s, b)) = self.drag.as_ref().and_then(|d| d.picture.as_ref()) {
            s.attach(yes.then_some(b), 0, 0);
            s.damage_buffer(0, 0, i32::MAX, i32::MAX);
            s.commit();
        }
    }

    /// `all`: nobody is going to fetch anything either.
    fn forget_drag(&mut self, all: bool) {
        let Some(d) = self.drag.take() else { return };
        if all {
            d.source.destroy();
        }
        if let Some((s, b)) = d.picture {
            s.destroy();
            b.destroy();
        }
    }

    fn came(&mut self, offer: WlDataOffer, serial: u32, at: (f32, f32), here: bool) {
        if let Some(o) = &mut self.over {
            // Not to be destroyed yet: that would end the drag.
            if let Some(old) = o.twin.replace(offer) {
                old.destroy();
            }
            return;
        }
        // Only one thing at a time is dragged.
        let ours = self.drag.is_some();
        let files = here && known(&offer).forms.iter().any(|f| f == LIST);
        offer.accept(serial, files.then(|| LIST.into()));
        if offer.version() >= 3 {
            let what = if files { DndAction::Copy } else { DndAction::empty() };
            offer.set_actions(what, what);
        }
        if ours && here {
            self.show_picture(false);
            self.tell.say(News::Back(at.0, at.1));
        }
        self.over = Some(Over { offer, twin: None, at, ours, files });
    }

    fn went(&mut self) {
        let Some(o) = self.over.take() else { return };
        let ours = o.ours && o.files;
        o.end(false);
        if ours {
            self.show_picture(true);
            self.tell.say(News::Away);
        }
    }

    fn dropped(&mut self) {
        let Some(o) = self.over.take() else { return };
        if !o.files {
            return o.end(false);
        }
        if o.ours {
            let (x, y) = o.at;
            o.end(true);
            self.forget_drag(false);
            return self.tell.say(News::Here(x, y));
        }
        let (back, wake) = self.back.clone();
        let Some(from) = receive(&o.offer, LIST.into()) else { return o.end(false) };
        super::thread("dropped", move || {
            let list = within(FETCH, move || read(from)).flatten();
            let files = Files::read(None, list.as_deref(), None).map_or(vec![], |f| f.items);
            let _ = back.send(Order::Fetched(o, files));
            poke(&wake);
        });
    }

    fn end(&mut self) {
        self.forget_drag(true);
        self.went();
        for s in self.seats.drain(..) {
            s.end();
        }
        if let Some(g) = self.given.take() {
            g.destroy();
        }
    }
}

impl Seat {
    /// The clipboard for text of our window has asked by now.
    fn ask_again(&mut self, m: Option<&WlDataDeviceManager>, qh: &QueueHandle<State>) {
        let new = m.map(|m| m.get_data_device(&self.seat, qh, ()));
        release([None, std::mem::replace(&mut self.ears.last, new)]);
    }

    fn end(self) {
        if let Some(o) = self.clipboard {
            o.destroy();
        }
        release([self.ears.first, self.ears.last]);
        if let Some(p) = self.pointer.filter(|p| p.version() >= 3) {
            p.release();
        }
        if let Some(k) = self.keyboard.filter(|k| k.version() >= 3) {
            k.release();
        }
        if self.seat.version() >= 5 {
            self.seat.release();
        }
    }
}

fn release(all: [Option<WlDataDevice>; 2]) {
    all.into_iter().flatten().filter(|d| d.version() >= 2).for_each(|d| d.release());
}

fn known(o: &WlDataOffer) -> std::sync::MutexGuard<'_, Known> {
    lock(o.data::<Shared>().expect("every offer is made with it"))
}

/// Have it written into a pipe.
fn receive(o: &WlDataOffer, form: String) -> Option<OwnedFd> {
    let (from, to) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC).ok()?;
    o.receive(form, to.as_fd());
    Some(from)
}

fn source(m: &WlDataDeviceManager, forms: Forms, qh: &QueueHandle<State>) -> WlDataSource {
    let forms = Arc::new(forms);
    let s = m.create_data_source(qh, forms.clone());
    // The others are names of X11.
    forms.iter().filter(|f| f.0.contains('/')).for_each(|f| s.offer(f.0.into()));
    s
}

/// One sheet or two, a little below the pointer.
fn picture(c: &WlCompositor, shm: &WlShm, many: bool, qh: &QueueHandle<State>) -> Option<(WlSurface, WlBuffer)> {
    const SIDE: u32 = 96;
    let sheet = |x: u32, y: u32| {
        format!(
            "<path d='M{x} {y}h16l8 8v20a2 2 0 0 1-2 2h-22a2 2 0 0 1-2-2v-26a2 2 0 0 1 2-2z' fill='#f7f8fa' stroke='#5b6472'/>\
             <path d='M{} {y}v8h8' fill='#dfe3ea' stroke='#5b6472'/>",
            x + 16
        )
    };
    let all = if many { sheet(20, 8) + &sheet(16, 13) } else { sheet(16, 10) };
    let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 48 48' width='48' height='48'>{all}</svg>");
    let (w, h, rgba) = crate::core::icontheme::svg_from(svg.as_bytes(), SIDE)?;
    let argb: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| {
            let times = |c: u8| (u16::from(c) * u16::from(a) / 255) as u8;
            u32::from_be_bytes([a, times(r), times(g), times(b)]).to_ne_bytes()
        })
        .collect();
    let mem = rustix::fs::memfd_create("platter-drag", rustix::fs::MemfdFlags::CLOEXEC).ok()?;
    std::io::Write::write_all(&mut std::fs::File::from(mem.try_clone().ok()?), &argb).ok()?;
    let (w, h) = (i32::try_from(w).ok()?, i32::try_from(h).ok()?);
    let pool = shm.create_pool(mem.as_fd(), i32::try_from(argb.len()).ok()?, qh, ());
    let buffer = pool.create_buffer(0, w, h, w * 4, wl_shm::Format::Argb8888, qh, ());
    pool.destroy();
    let s = c.create_surface(qh, ());
    // Two of its points are one on the screen, so that it is sharp on fine ones.
    s.set_buffer_scale(2);
    Some((s, buffer))
}

// ---------------------------------------------------------------- what is heard

impl Dispatch<WlRegistry, GlobalListContents> for State {
    fn event(
        s: &mut Self,
        r: &WlRegistry,
        e: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match e {
            wl_registry::Event::Global { name, interface, version } if interface == WlSeat::interface().name => {
                s.new_seat(r, name, version, qh);
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(i) = s.seats.iter().position(|s| s.name == name) {
                    s.seats.remove(i).end();
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSeat, ()> for State {
    fn event(s: &mut Self, w: &WlSeat, e: wl_seat::Event, (): &(), _: &Connection, qh: &QueueHandle<Self>) {
        let wl_seat::Event::Capabilities { capabilities: WEnum::Value(has) } = e else { return };
        let Some(s) = s.seats.iter_mut().find(|s| s.seat == *w) else { return };
        if has.contains(Capability::Pointer) {
            s.pointer.get_or_insert_with(|| w.get_pointer(qh, ()));
        } else if let Some(p) = s.pointer.take().filter(|p| p.version() >= 3) {
            p.release();
        }
        if has.contains(Capability::Keyboard) {
            s.keyboard.get_or_insert_with(|| w.get_keyboard(qh, ()));
        } else if let Some(k) = s.keyboard.take().filter(|k| k.version() >= 3) {
            k.release();
            // When there is one again, the clipboard for text asks again.
            s.ears.unsure = true;
        }
    }
}

impl Dispatch<WlPointer, ()> for State {
    fn event(s: &mut Self, p: &WlPointer, e: wl_pointer::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        let Some(seat) = s.seats.iter_mut().find(|s| s.pointer.as_ref() == Some(p)) else { return };
        match e {
            wl_pointer::Event::Enter { surface, .. } => seat.pointed = Some(&surface) == s.surface.as_ref(),
            wl_pointer::Event::Leave { .. } => (seat.pointed, seat.press) = (false, None),
            wl_pointer::Event::Button { serial, button, state, .. } => {
                let down = state == WEnum::Value(ButtonState::Pressed);
                if down {
                    seat.last = Some(serial);
                }
                if button == LEFT {
                    seat.press = (down && seat.pointed).then_some(serial);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlKeyboard, ()> for State {
    fn event(s: &mut Self, k: &WlKeyboard, e: wl_keyboard::Event, (): &(), _: &Connection, qh: &QueueHandle<Self>) {
        let Some(seat) = s.seats.iter_mut().find(|s| s.keyboard.as_ref() == Some(k)) else { return };
        match e {
            wl_keyboard::Event::Enter { serial, surface, .. } => {
                s.focused = Some(&surface) == s.surface.as_ref();
                seat.last = Some(serial);
                if let Some(f) = s.front.take_if(|_| s.focused) {
                    let _ = f.send(true);
                }
            }
            wl_keyboard::Event::Leave { .. } => {
                s.focused = false;
                // Not while it may be saying something.
                if seat.ears.unsure && s.drag.is_none() && s.over.is_none() {
                    seat.ears.unsure = false;
                    seat.ask_again(s.manager.as_ref(), qh);
                }
            }
            wl_keyboard::Event::Key { serial, .. } => seat.last = Some(serial),
            _ => {}
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(s: &mut Self, d: &WlDataDevice, e: wl_data_device::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {
        use wl_data_device::Event::{Drop, Enter, Leave, Motion, Selection};
        match e {
            Enter { serial, surface, x, y, id: Some(offer) } => {
                let here = Some(&surface) == s.surface.as_ref();
                s.came(offer, serial, (x as f32, y as f32), here);
            }
            Motion { x, y, .. } => {
                if let Some(o) = &mut s.over {
                    o.at = (x as f32, y as f32);
                    if o.ours && o.files {
                        s.tell.say(News::Back(o.at.0, o.at.1));
                    }
                }
            }
            Leave => s.went(),
            Drop => s.dropped(),
            Selection { id } => {
                s.tell.found(id.as_ref().is_some_and(|o| known(o).forms.contains(&*MARK)));
                let seat =
                    s.seats.iter_mut().find(|s| [s.ears.first.as_ref(), s.ears.last.as_ref()].contains(&Some(d)));
                let old = match seat {
                    Some(seat) => std::mem::replace(&mut seat.clipboard, id),
                    None => id,
                };
                if let Some(o) = old {
                    o.destroy();
                }
            }
            _ => {}
        }
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, Shared::default()),
    ]);
}

impl Dispatch<WlDataOffer, Shared> for State {
    fn event(
        _: &mut Self,
        _: &WlDataOffer,
        e: wl_data_offer::Event,
        k: &Shared,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            wl_data_offer::Event::Offer { mime_type } => lock(k).forms.push(mime_type),
            wl_data_offer::Event::Action { dnd_action } => {
                lock(k).copy = matches!(dnd_action, WEnum::Value(a) if a.contains(DndAction::Copy));
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataSource, Arc<Forms>> for State {
    fn event(
        s: &mut Self,
        w: &WlDataSource,
        e: wl_data_source::Event,
        forms: &Arc<Forms>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use wl_data_source::Event::{Cancelled, DndDropPerformed, DndFinished, Send};
        let dragged = s.drag.as_ref().is_some_and(|d| d.source == *w);
        match e {
            Send { mime_type, fd } => {
                let forms = forms.clone();
                // Whoever wants it may take its time to read.
                super::thread("give", move || {
                    if let Some((_, b)) = forms.iter().find(|f| f.0 == mime_type) {
                        let _ = std::io::Write::write_all(&mut std::fs::File::from(fd), b);
                    }
                });
            }
            // They may still be fetched, but the user is done. If it was in our
            // window, that hears of it as whoever takes them.
            DndDropPerformed if dragged && s.over.is_none() => {
                s.forget_drag(false);
                s.tell.say(News::Ended);
            }
            DndFinished => w.destroy(),
            Cancelled => {
                w.destroy();
                if s.given.as_ref() == Some(w) {
                    s.given = None;
                }
                if dragged {
                    s.forget_drag(false);
                    s.tell.say(News::Ended);
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlSurface, ()> for State {
    fn event(_: &mut Self, _: &WlSurface, _: wl_surface::Event, (): &(), _: &Connection, _: &QueueHandle<Self>) {}
}

delegate_noop!(State: WlCompositor);
delegate_noop!(State: WlDataDeviceManager);
delegate_noop!(State: WlShmPool);
delegate_noop!(State: XdgActivationV1);
delegate_noop!(State: ignore WlShm);
delegate_noop!(State: ignore WlBuffer);
