//! Platter: a fast, drive-first file manager for Linux.
//!
//! [`core`] is everything that touches the disk and knows nothing of windows.
//! [`ui`] is the window. `docs/ARCHITECTURE.md` shows how the two work together.

pub mod args;
pub mod core;
pub mod ui;

/// What the desktop knows this app by: the name of its `.desktop` file, its
/// icon, and the class of its window. It is written in one place only, also for
/// the packages.
pub const APP_ID: &str = include_str!("../packaging/app-id").trim_ascii_end();

/// Does a window show this place already? Then it comes to the front.
pub fn shown_already(place: &args::Place) -> bool {
    let at = match place {
        // It would open what was open the last time.
        args::Place::Drives => {
            let c = core::config::Config::load().0;
            let last = if c.reopen { c.tabs.into_iter().next() } else { None };
            last.or_else(|| c.home_first.then(core::places::home))
        }
        args::Place::Path(p) => Some(p.clone()),
        args::Place::Trash | args::Place::Server(_) => return false,
    };
    let token = std::env::var("XDG_ACTIVATION_TOKEN").ok().filter(|t| !t.is_empty());
    let yes = core::single::show(at.as_deref(), token.as_deref());
    if yes {
        ui::frame::started();
    }
    yes
}

/// Open the window and stay until it is closed. `born` is when the program was
/// started, `follow` whether another window tells how to look, and `sorry` something to say about the command line.
pub fn open(
    place: args::Place,
    mut look: Option<core::config::Look>,
    follow: bool,
    sorry: Option<String>,
    born: std::time::Instant,
) -> eframe::Result {
    use eframe::egui;
    use ui::frame;
    use winit::{event_loop::EventLoop, platform::run_on_demand::EventLoopExtRunOnDemand};

    core::log::start();
    core::proc::allow_many_files();
    let (mut config, bad) = core::config::Config::load();
    if let Some(b) = &bad {
        log::error!("{b}");
    }
    let follow = follow.then(core::looks::listen).and_then(|l| l.ok()).map(|(first, later)| {
        let mut desktop = None;
        if let Some(l) = first {
            core::looks::take(&l, &mut config, desktop.insert(Default::default()));
            look = None;
        }
        ui::Follow { desktop, later }
    });
    let icon = image::load_from_memory(include_bytes!("../assets/platter.png"))
        .map(|i| {
            let i = i.into_rgba8();
            egui::IconData { width: i.width(), height: i.height(), rgba: i.into_raw() }
        })
        .unwrap_or_default();
    // Our own title bar needs room around it for the shadow.
    let rim = if config.own_frame && frame::composited() { frame::RIM } else { 0.0 };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_app_id(APP_ID)
            .with_title("Platter")
            .with_icon(icon)
            .with_decorations(!config.own_frame)
            .with_transparent(true)
            .with_inner_size(frame::outer(config.window, rim))
            .with_maximized(config.maximised)
            .with_min_inner_size(frame::outer(core::config::SMALLEST, rim)),
        ..Default::default()
    };
    // Like `eframe::run_native`, but with something between the connection to the
    // desktop and the window.
    let mut events = EventLoop::<eframe::UserEvent>::with_user_event().build()?;
    let way = ui::wayland::Link::of(&events);
    let (w, opened) = (way.clone(), std::cell::Cell::new(false));
    let make = |cc: &eframe::CreationContext<'_>| -> Box<dyn eframe::App> {
        opened.set(true);
        let views = core::views::Views::load(&core::views::file());
        Box::new(ui::App::new(cc, ui::Start { config, views, bad: bad.or(sorry), place, look, follow, born, way: w }))
    };
    let mut window = eframe::create_native(APP_ID, options, Box::new(|cc| Ok(make(cc))), &events);
    let ran = events.run_app_on_demand(&mut window);
    drop(window);
    if let Some(w) = way {
        w.end();
    }
    ran?;
    if opened.get() {
        return Ok(());
    }
    let log = core::log::file();
    Err(eframe::Error::AppCreation(format!("the window could not be opened. {} says why.", log.display()).into()))
}
