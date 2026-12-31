//! The edge of the window: our own title bar, round corners, a shadow, and
//! places to pull at to change the size.
//!
//! The window is transparent and a little larger than what one sees; the rest
//! is room for the shadow. The window manager is told how wide that rim is
//! (`_GTK_FRAME_EXTENTS`, as every GTK program does), so that maximising and
//! snapping to an edge work on the visible part. While the window fills the
//! screen or half of it the corners are square; without a compositor there is
//! no rim either.

use std::sync::atomic::{AtomicU8, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use eframe::egui::{self, CursorIcon, Modifiers, Pos2, Rect, ResizeDirection, ViewportCommand, vec2};
use eframe::{egui_glow, glow};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::connection::Connection;
use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, KeyButMask, PropMode, Rectangle,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use super::theme::Theme;
use crate::core::sync::lock;

/// Room for the shadow on every side.
pub const RIM: f32 = 30.0;
/// How round the corners of the window are.
pub const ROUND: f32 = 12.0;
/// How far outside the visible edge it can still be pulled.
const GRIP: f32 = 7.0;

const COMPOSITED: u8 = 1;
const FILLS: u8 = 2;
const MAXIMISED: u8 = 4;
/// The window manager knows about rims.
const ROOM: u8 = 8;
/// What is typed goes to this window.
const FOCUS: u8 = 16;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _GTK_FRAME_EXTENTS,
        _GTK_EDGE_CONSTRAINTS,
        _GTK_SHOW_WINDOW_MENU,
        _NET_WM_STATE,
        _NET_WM_STATE_MAXIMIZED_VERT,
        _NET_WM_STATE_MAXIMIZED_HORZ,
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_OPAQUE_REGION,
        _NET_SUPPORTED,
        _NET_ACTIVE_WINDOW,
    }
}

struct X {
    conn: RustConnection,
    window: u32,
    root: u32,
    atoms: Atoms,
    /// Owned by the compositor, if one is running.
    manager: Atom,
}

impl X {
    fn connect(window: u32) -> Option<Self> {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let atoms = Atoms::new(&conn).ok()?.reply().ok()?;
        let manager = conn.intern_atom(false, format!("_NET_WM_CM_S{screen}").as_bytes()).ok()?.reply().ok()?.atom;
        let root = conn.setup().roots[screen].root;
        Some(Self { conn, window, root, atoms, manager })
    }

    fn read(&self) -> Option<u8> {
        let mut s = 0;
        if self.conn.get_selection_owner(self.manager).ok()?.reply().ok()?.owner != 0
            && self.conn.get_geometry(self.window).ok()?.reply().ok()?.depth == 32
        {
            s |= COMPOSITED;
        }
        if self.conn.get_input_focus().ok()?.reply().ok()?.focus == self.window {
            s |= FOCUS;
        }
        let a = &self.atoms;
        if knows(&self.conn, self.root, a._NET_SUPPORTED, a._GTK_FRAME_EXTENTS).unwrap_or(false) {
            s |= ROOM;
        }
        let list = |p: Atom, kind: Atom| -> Option<Vec<u32>> {
            Some(self.conn.get_property(false, self.window, p, kind, 0, 64).ok()?.reply().ok()?.value32()?.collect())
        };
        let state = list(a._NET_WM_STATE, AtomEnum::ATOM.into()).unwrap_or_default();
        let (tall, wide) =
            (state.contains(&a._NET_WM_STATE_MAXIMIZED_VERT), state.contains(&a._NET_WM_STATE_MAXIMIZED_HORZ));
        if tall && wide {
            s |= MAXIMISED;
        }
        let full = tall || wide || state.contains(&a._NET_WM_STATE_FULLSCREEN);
        // Bit 0, 2, 4 and 6: this edge rests against another window or the
        // edge of the screen.
        let snapped = list(a._GTK_EDGE_CONSTRAINTS, AtomEnum::CARDINAL.into())
            .is_some_and(|v| v.first().is_some_and(|b| b & 0b0101_0101 != 0));
        if full || snapped {
            s |= FILLS;
        }
        Some(s)
    }

    /// Come onto the screen maximised. The window library asks the window manager for
    /// it, which does not listen for a window that it does not know yet. What is
    /// written on the window by then counts.
    fn maximise(&self) {
        let a = &self.atoms;
        let both = [a._NET_WM_STATE_MAXIMIZED_VERT, a._NET_WM_STATE_MAXIMIZED_HORZ];
        let _ = self.conn.change_property32(PropMode::REPLACE, self.window, a._NET_WM_STATE, AtomEnum::ATOM, &both);
        let _ = self.conn.flush();
    }

    /// The keys held right now, whoever is told about them.
    fn held(&self) -> Option<Modifiers> {
        let m = self.conn.query_pointer(self.root).ok()?.reply().ok()?.mask;
        let ctrl = m.contains(KeyButMask::CONTROL);
        Some(Modifiers {
            alt: m.contains(KeyButMask::MOD1),
            ctrl,
            shift: m.contains(KeyButMask::SHIFT),
            mac_cmd: false,
            command: ctrl,
        })
    }

    /// Follow what the desktop does with the window, until it is gone.
    fn follow(&self, state: &AtomicU8, tell: impl Fn()) -> Option<()> {
        let c = &self.conn;
        c.change_window_attributes(
            self.window,
            &ChangeWindowAttributesAux::new()
                .event_mask(EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY | EventMask::FOCUS_CHANGE),
        )
        .ok()?;
        if c.xfixes_query_version(5, 0).ok()?.reply().is_ok() {
            let m = SelectionEventMask::SET_SELECTION_OWNER
                | SelectionEventMask::SELECTION_WINDOW_DESTROY
                | SelectionEventMask::SELECTION_CLIENT_CLOSE;
            c.xfixes_select_selection_input(self.root, self.manager, m).ok()?;
        }
        c.flush().ok()?;
        loop {
            let s = self.read()?;
            if state.swap(s, Relaxed) != s {
                tell();
            }
            loop {
                use x11rb::protocol::Event::*;
                match c.wait_for_event().ok()? {
                    PropertyNotify(e)
                        if e.atom == self.atoms._NET_WM_STATE || e.atom == self.atoms._GTK_EDGE_CONSTRAINTS =>
                    {
                        break;
                    }
                    XfixesSelectionNotify(_) | FocusIn(_) | FocusOut(_) => break,
                    DestroyNotify(e) if e.window == self.window => return None,
                    _ => {}
                }
            }
        }
    }
}

/// Does the window manager support this?
fn knows(c: &RustConnection, root: u32, supported: Atom, what: Atom) -> Option<bool> {
    let r = c.get_property(false, root, supported, AtomEnum::ATOM, 0, 4096).ok()?.reply().ok()?;
    Some(r.value32()?.any(|a| a == what))
}

/// What the window manager was told last.
#[derive(Clone, Copy, PartialEq, Default)]
struct Told {
    rim: u32,
    size: (u32, u32),
    round: u32,
}

/// What we draw around the window ourselves.
pub struct Frame {
    x: Option<Arc<X>>,
    state: Arc<AtomicU8>,
    told: Told,
    painter: Arc<Mutex<Paint>>,
    /// The size of the app. The rim and the corners do not grow with it, as
    /// they belong to the desktop.
    pub zoom: f32,
    focused: bool,
    held: bool,
}

/// Tell the desktop that the program it has started is there, although no window
/// of it will come. Otherwise the pointer shows for a while that it is waiting.
pub fn started() {
    let Some(id) = std::env::var("DESKTOP_STARTUP_ID").ok().filter(|i| !i.is_empty()) else { return };
    let tell = || -> Result<(), Box<dyn std::error::Error>> {
        use x11rb::protocol::xproto::{ClientMessageData, ClientMessageEvent, CreateWindowAux, WindowClass};
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let begin = conn.intern_atom(false, b"_NET_STARTUP_INFO_BEGIN")?.reply()?.atom;
        let more = conn.intern_atom(false, b"_NET_STARTUP_INFO")?.reply()?.atom;
        // Never shown. It only says who is speaking.
        let me = conn.generate_id()?;
        conn.create_window(0, me, root, -1, -1, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new())?;
        let words = format!("remove: ID=\"{}\"\0", id.replace('\\', "\\\\").replace('"', "\\\""));
        for (k, part) in words.as_bytes().chunks(20).enumerate() {
            let mut b = [0u8; 20];
            b[..part.len()].copy_from_slice(part);
            let kind = if k == 0 { begin } else { more };
            let e = ClientMessageEvent::new(8, me, kind, ClientMessageData::from(b));
            conn.send_event(false, root, EventMask::PROPERTY_CHANGE, e)?;
        }
        conn.get_input_focus()?.reply()?; // Until all of it has arrived.
        Ok(())
    };
    let _ = tell();
}

/// Will there be a rim? Asked before the window is made, which has to be
/// larger then.
pub fn composited() -> bool {
    let ask = || {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let a = conn.intern_atom(false, format!("_NET_WM_CM_S{screen}").as_bytes()).ok()?.reply().ok()?.atom;
        let on = conn.get_selection_owner(a).ok()?.reply().ok()?.owner != 0;
        let a = Atoms::new(&conn).ok()?.reply().ok()?;
        Some(on && knows(&conn, conn.setup().roots[screen].root, a._NET_SUPPORTED, a._GTK_FRAME_EXTENTS)?)
    };
    std::env::var_os("WAYLAND_DISPLAY").is_none_or(|v| v.is_empty()) && ask().unwrap_or(false)
}

impl Frame {
    /// Look at the window that has just been made, and is not on the screen yet.
    pub fn new(cc: &eframe::CreationContext<'_>, maximised: bool) -> Self {
        let state = Arc::new(AtomicU8::new(0));
        let window = match cc.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Xlib(h)) => Some(h.window as u32),
            Ok(RawWindowHandle::Xcb(h)) => Some(h.window.get()),
            // Wayland always composes, but leaves no room for a shadow here.
            Ok(RawWindowHandle::Wayland(_)) => {
                state.store(COMPOSITED, Relaxed);
                None
            }
            _ => None,
        };
        let x = window.and_then(X::connect).map(Arc::new);
        if let Some(x) = &x {
            if maximised {
                x.maximise();
            }
            // Known before the first frame, so that nothing jumps.
            state.store(x.read().unwrap_or(0), Relaxed);
            let (x, s, ctx) = (x.clone(), state.clone(), cc.egui_ctx.clone());
            super::thread("window", move || {
                x.follow(&s, || ctx.request_repaint());
            });
        }
        Self { x, state, told: Told::default(), painter: Default::default(), zoom: 1.0, focused: false, held: false }
    }

    fn has(&self, bit: u8) -> bool {
        self.state.load(Relaxed) & bit != 0
    }

    /// It takes up the whole screen, or half of it.
    pub fn fills(&self) -> bool {
        self.has(FILLS)
    }

    /// Does it fill the screen?
    pub fn maximised(&self) -> bool {
        self.has(MAXIMISED)
    }

    /// The same on Wayland too, where only the window library is told.
    pub fn fills_screen(&self, ctx: &egui::Context) -> bool {
        self.maximised() || (self.x.is_none() && ctx.input(|i| i.viewport().maximized) == Some(true))
    }

    /// Can there be round corners and a shadow?
    pub fn composed(&self) -> bool {
        self.has(COMPOSITED)
    }

    /// Room for the shadow. `own`: we draw the title bar.
    pub fn rim(&self, own: bool) -> f32 {
        if own && self.x.is_some() && self.composed() && self.has(ROOM) { RIM / self.zoom } else { 0.0 }
    }

    /// The corners as they are now.
    pub fn round(&self, own: bool) -> f32 {
        if own && self.composed() && !self.fills() { ROUND / self.zoom } else { 0.0 }
    }

    /// Tell the window manager which part of the window is the window. `zoom` is the
    /// size of the app in this frame. Ours is one behind in the first one, and the
    /// window manager would go by a wrong rim ever after.
    pub fn tell(&mut self, own: bool, size: egui::Vec2, scale: f32, zoom: f32) {
        let px = |v: f32| (v * scale).round().max(0.0) as u32;
        let own_px = |v: f32| px(v * self.zoom / zoom);
        let now = Told { rim: own_px(self.rim(own)), size: (px(size.x), px(size.y)), round: own_px(self.round(own)) };
        if now == self.told {
            return;
        }
        let Some(x) = &self.x else { return };
        let (w, h, m, r) = (now.size.0, now.size.1, now.rim, now.round);
        if w <= 2 * (m + r) || h <= 2 * (m + r) {
            return;
        }
        let a = &x.atoms;
        let put =
            |p: Atom, v: &[u32]| drop(x.conn.change_property32(PropMode::REPLACE, x.window, p, AtomEnum::CARDINAL, v));
        if now.rim != self.told.rim {
            put(a._GTK_FRAME_EXTENTS, &[m; 4]);
        }
        // Lets the desktop skip whatever is behind the solid part.
        put(a._NET_WM_OPAQUE_REGION, &[m + r, m, w - 2 * (m + r), h - 2 * m, m, m + r, w - 2 * m, h - 2 * (m + r)]);
        // Clicks on the shadow go to what is below it.
        let shape = || -> Option<()> {
            let g = m.saturating_sub(px(GRIP / self.zoom));
            let region = x.conn.generate_id().ok()?;
            x.conn
                .xfixes_create_region(
                    region,
                    &[Rectangle { x: g as i16, y: g as i16, width: (w - 2 * g) as u16, height: (h - 2 * g) as u16 }],
                )
                .ok()?;
            x.conn.xfixes_set_window_shape_region(x.window, x11rb::protocol::shape::SK::INPUT, 0, 0, region).ok()?;
            x.conn.xfixes_destroy_region(region).ok()?;
            Some(())
        };
        shape();
        let _ = x.conn.flush();
        self.told = now;
    }

    /// Set right what the window library says about the keyboard.
    ///
    /// A desktop can keep a key for itself. Cinnamon does so with the left Ctrl
    /// if that shows where the pointer is. As long as such a key is down, the
    /// library believes that the window has lost the keyboard and that nothing
    /// is held, so Ctrl and the wheel would only work with the other Ctrl key.
    pub fn keyboard(&mut self, raw: &mut egui::RawInput) {
        let Some(x) = &self.x else { return };
        let told = raw.focused;
        raw.focused = told || self.has(FOCUS);
        raw.events.retain(|e| !matches!(e, egui::Event::WindowFocused(_)));
        if raw.focused != self.focused {
            self.focused = raw.focused;
            raw.events.insert(0, egui::Event::WindowFocused(raw.focused));
        }
        // Asked only while there is something to put right. This also makes the
        // wheel work with Ctrl while the pointer is over the window, but another
        // one is being used.
        if told || (raw.events.is_empty() && !self.held) {
            self.held &= !told;
            return;
        }
        let Some(m) = x.held() else { return };
        self.held = m.any();
        put_right(&mut raw.events, m);
    }

    /// Which edge this place belongs to.
    fn edge(at: Pos2, r: Rect, inside: f32) -> Option<ResizeDirection> {
        use ResizeDirection::*;
        if !r.expand(GRIP).contains(at) || r.shrink(inside).contains(at) {
            return None;
        }
        let c = 16.0;
        let (left, right) = (at.x < r.min.x + c, at.x > r.max.x - c);
        let (up, down) = (at.y < r.min.y + c, at.y > r.max.y - c);
        Some(match (left, right, up, down) {
            (true, _, true, _) => NorthWest,
            (_, true, true, _) => NorthEast,
            (true, _, _, true) => SouthWest,
            (_, true, _, true) => SouthEast,
            _ if at.x < r.min.x + inside => West,
            _ if at.x > r.max.x - inside => East,
            _ if at.y < r.min.y + inside => North,
            _ => South,
        })
    }

    fn pull(&self, own: bool, at: Pos2, r: Rect) -> Option<ResizeDirection> {
        // Without a rim there is only the very edge of the window to pull at.
        let inside = if self.rim(own) > 0.0 { 1.5 } else { 4.0 };
        if own && !self.fills() { Self::edge(at, r, inside) } else { None }
    }

    /// Change the size by pulling an edge. The press is taken out, or whatever
    /// is next to the edge would be clicked too.
    pub fn grab(&self, ctx: &egui::Context, own: bool, r: Rect, events: &mut Vec<egui::Event>) {
        events.retain(|e| {
            if let egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } = e
                && let Some(dir) = self.pull(own, *pos, r)
            {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
                return false;
            }
            true
        });
    }

    /// Show by the pointer that an edge can be pulled.
    pub fn edges(&self, ctx: &egui::Context, own: bool, r: Rect) {
        let Some(dir) = ctx.pointer_latest_pos().and_then(|p| self.pull(own, p, r)) else { return };
        if ctx.input(|i| i.pointer.any_down()) {
            return; // Something else is being dragged over the edge.
        }
        use ResizeDirection::*;
        ctx.set_cursor_icon(match dir {
            North | South => CursorIcon::ResizeVertical,
            East | West => CursorIcon::ResizeHorizontal,
            NorthWest | SouthEast => CursorIcon::ResizeNwSe,
            NorthEast | SouthWest => CursorIcon::ResizeNeSw,
        });
    }

    /// Something that brings the window to the front, from any thread. Wayland
    /// lets no program do that by itself.
    pub fn front(&self) -> Option<impl Fn() -> bool + Send + 'static> {
        let x = self.x.clone()?;
        Some(move || {
            // 2: asked for by the user, as by a panel. Otherwise many desktops
            // would only let it blink.
            let e = x11rb::protocol::xproto::ClientMessageEvent::new(
                32,
                x.window,
                x.atoms._NET_ACTIVE_WINDOW,
                [2, 0, 0, 0, 0],
            );
            let to = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
            knows(&x.conn, x.root, x.atoms._NET_SUPPORTED, x.atoms._NET_ACTIVE_WINDOW) == Some(true)
                && x.conn.send_event(false, x.root, to, e).is_ok_and(|c| c.check().is_ok())
        })
    }

    /// The menu the desktop shows for a title bar.
    pub fn menu(&self, at: Pos2, scale: f32) {
        let Some(x) = &self.x else { return };
        let show = || -> Option<()> {
            let p = x
                .conn
                .translate_coordinates(x.window, x.root, (at.x * scale) as i16, (at.y * scale) as i16)
                .ok()?
                .reply()
                .ok()?;
            let e = x11rb::protocol::xproto::ClientMessageEvent::new(
                32,
                x.window,
                x.atoms._GTK_SHOW_WINDOW_MENU,
                [2, p.dst_x as u32, p.dst_y as u32, 0, 0],
            );
            x.conn
                .send_event(false, x.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, e)
                .ok()?;
            x.conn.flush().ok()
        };
        show();
    }

    /// Cut the corners off everything drawn so far, and put the shadow around.
    pub fn paint(&self, ctx: &egui::Context, own: bool, t: &Theme, r: Rect, focused: bool) {
        if !own {
            return;
        }
        let (rim, round) = (self.rim(own), self.round(own));
        let whole = ctx.viewport_rect();
        let p =
            ctx.layer_painter(egui::LayerId::new(egui::Order::Debug, egui::Id::unique("edge"))).with_clip_rect(whole);
        if !self.fills() {
            // A thin line, or a dark window would melt into a dark one below.
            let line = if t.dark { egui::Color32::from_white_alpha(34) } else { egui::Color32::from_black_alpha(30) };
            p.rect_stroke(r, round, egui::Stroke::new(1.0 / self.zoom, line), egui::StrokeKind::Inside);
        }
        if round == 0.0 {
            return;
        }
        let (paint, zoom) = (self.painter.clone(), self.zoom);
        let strength = if focused { 1.0 } else { 0.55 } * if t.dark { 1.25 } else { 1.0 };
        let call = egui_glow::CallbackFn::new(move |info, painter| {
            let k = info.pixels_per_point;
            lock(&paint).draw(painter.gl(), info.screen_size_px, rim * k, round * k, k / zoom, strength);
        });
        p.add(egui::PaintCallback { rect: whole, callback: Arc::new(call) });
    }
}

#[derive(Default)]
struct Paint {
    ready: Option<Option<(glow::Program, glow::VertexArray)>>,
}

const VERTEX: &str = "
void main() {
    vec2 p = vec2(gl_VertexID & 1, gl_VertexID >> 1);
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}";

/// `step` 0 keeps what is inside the round corners; 1 is the shadow.
const PIXEL: &str = "
uniform vec4 box;     // centre and half size of the window
uniform vec3 shape;   // corner radius, pixels per point, strength
uniform int step;
out vec4 colour;
float dist(vec2 p, vec2 b, float r) {
    vec2 q = abs(p) - b + r;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - r;
}
void main() {
    vec2 p = gl_FragCoord.xy - box.xy;
    if (step == 0) {
        colour = vec4(clamp(0.5 - dist(p, box.zw, shape.x), 0.0, 1.0));
        return;
    }
    float k = shape.y;
    float far = max(dist(p + vec2(0.0, 7.0 * k), box.zw, shape.x + 4.0 * k), 0.0) / (10.5 * k);
    float near = max(dist(p + vec2(0.0, 1.5 * k), box.zw, shape.x), 0.0) / (3.0 * k);
    float a = 0.30 * exp(-far * far) + 0.20 * exp(-near * near);
    colour = vec4(0.0, 0.0, 0.0, a * shape.z);
}";

impl Paint {
    fn draw(&mut self, gl: &glow::Context, size: [u32; 2], rim: f32, round: f32, scale: f32, strength: f32) {
        use glow::HasContext;
        // SAFETY: called while painting, with the context current. egui sets
        // up its own state again afterwards.
        unsafe {
            let Some((program, vao)) = *self.ready.get_or_insert_with(|| build(gl)) else { return };
            let (w, h) = (size[0] as i32, size[1] as i32);
            gl.viewport(0, 0, w, h);
            gl.use_program(Some(program));
            gl.bind_vertex_array(Some(vao));
            gl.enable(glow::SCISSOR_TEST);
            gl.enable(glow::BLEND);
            let place = |n: &str| gl.get_uniform_location(program, n);
            let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
            gl.uniform_4_f32(place("box").as_ref(), cx, cy, cx - rim, cy - rim);
            gl.uniform_3_f32(place("shape").as_ref(), round, scale, strength);
            // Only the edges: the middle stays as it is. Four pieces that do
            // not overlap, or the corners would be cut twice.
            let e = (rim + round).ceil() as i32 + 1;
            let strips = [[0, 0, w, e], [0, h - e, w, e], [0, e, e, h - 2 * e], [w - e, e, e, h - 2 * e]];
            for (step, from, to) in [(0, glow::ZERO, glow::SRC_ALPHA), (1, glow::ONE_MINUS_DST_ALPHA, glow::ONE)] {
                gl.uniform_1_i32(place("step").as_ref(), step);
                gl.blend_equation(glow::FUNC_ADD);
                gl.blend_func(from, to);
                for [x, y, w, h] in strips {
                    if w > 0 && h > 0 {
                        gl.scissor(x, y, w, h);
                        gl.draw_arrays(glow::TRIANGLE_STRIP, 0, 4);
                    }
                }
            }
            gl.bind_vertex_array(None);
        }
    }
}

/// `None` if this graphics driver is too old. The corners are square then.
unsafe fn build(gl: &glow::Context) -> Option<(glow::Program, glow::VertexArray)> {
    use glow::HasContext;
    unsafe {
        let version = gl.get_parameter_string(glow::SHADING_LANGUAGE_VERSION);
        let head = if version.contains("ES") {
            "#version 300 es\nprecision highp float;\nprecision highp int;\n"
        } else {
            "#version 140\n"
        };
        let program = gl.create_program().ok()?;
        for (kind, text) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, PIXEL)] {
            let s = gl.create_shader(kind).ok()?;
            gl.shader_source(s, &format!("{head}{text}"));
            gl.compile_shader(s);
            if !gl.get_shader_compile_status(s) {
                eprintln!("platter: corners: {}", gl.get_shader_info_log(s));
                return None;
            }
            gl.attach_shader(program, s);
        }
        gl.link_program(program);
        if !gl.get_program_link_status(program) {
            eprintln!("platter: corners: {}", gl.get_program_info_log(program));
            return None;
        }
        Some((program, gl.create_vertex_array().ok()?))
    }
}

/// These keys were held during all of these events.
fn put_right(events: &mut Vec<egui::Event>, m: Modifiers) {
    use egui::Event::*;
    events.retain(|e| !matches!(e, ModifiersChanged(_)));
    for e in events.iter_mut() {
        if let PointerButton { modifiers, .. } | MouseWheel { modifiers, .. } = e {
            *modifiers = m;
        }
    }
    // After the focus, as losing that clears the keys.
    let at = events.iter().take_while(|e| matches!(e, WindowFocused(_))).count();
    events.insert(at, ModifiersChanged(m));
}

/// The left edge of `r` from top to bottom, with a round corner at both ends.
/// The first half of the points belongs to the upper corner.
pub fn beside_sidebar(r: Rect, round: f32) -> Vec<Pos2> {
    const STEPS: usize = 12;
    let arc = |k: usize| {
        let a = k as f32 / STEPS as f32 * std::f32::consts::FRAC_PI_2;
        vec2(1.0 - a.sin(), 1.0 - a.cos()) * round
    };
    let up = (0..=STEPS).map(|k| r.min + arc(k));
    let down = (0..=STEPS).rev().map(|k| egui::pos2(r.min.x + arc(k).x, r.max.y - arc(k).y));
    up.chain(down).collect()
}

/// The size the whole window needs for a visible part of this size.
pub fn outer(size: (f32, f32), rim: f32) -> egui::Vec2 {
    vec2(size.0 + 2.0 * rim, size.1 + 2.0 * rim)
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::pos2;

    #[test]
    fn a_key_the_desktop_keeps_still_counts() {
        use egui::Event::*;
        let wheel = |modifiers| MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, 1.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers,
        };
        let mut e = vec![WindowFocused(true), ModifiersChanged(Modifiers::NONE), wheel(Modifiers::NONE)];
        put_right(&mut e, Modifiers::CTRL);
        assert_eq!(e, [WindowFocused(true), ModifiersChanged(Modifiers::CTRL), wheel(Modifiers::CTRL)]);
    }

    #[test]
    fn the_line_beside_the_sidebar() {
        let l = beside_sidebar(Rect::from_min_max(pos2(100.0, 0.0), pos2(500.0, 300.0)), 12.0);
        let near = |i: usize, x: f32, y: f32| assert!(l[i].distance(pos2(x, y)) < 0.01, "{:?}", l[i]);
        near(0, 112.0, 0.0);
        near(l.len() / 2 - 1, 100.0, 12.0);
        near(l.len() / 2, 100.0, 288.0);
        near(l.len() - 1, 112.0, 300.0);
    }

    #[test]
    fn edges_and_corners() {
        use ResizeDirection::*;
        let r = Rect::from_min_max(pos2(30.0, 30.0), pos2(530.0, 430.0));
        let e = |x: f32, y: f32| Frame::edge(pos2(x, y), r, 1.5);
        assert_eq!(
            [e(200.0, 200.0), e(10.0, 200.0), e(26.0, 200.0), e(532.0, 200.0)],
            [None, None, Some(West), Some(East)]
        );
        assert_eq!(
            [e(200.0, 28.0), e(200.0, 433.0), e(28.0, 40.0), e(531.0, 431.0)],
            [Some(North), Some(South), Some(NorthWest), Some(SouthEast)]
        );
        assert_eq!([e(520.0, 27.0), e(40.0, 432.0), e(34.0, 34.0)], [Some(NorthEast), Some(SouthWest), None]);
    }
}
