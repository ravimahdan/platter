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

/// Open the window and stay until it is closed. `born` is when the program was
/// started, and `sorry` something to say about the command line.
pub fn open(
    place: args::Place,
    look: Option<core::config::Look>,
    sorry: Option<String>,
    born: std::time::Instant,
) -> eframe::Result {
    use eframe::egui;
    use ui::frame;

    core::log::start();
    core::proc::allow_many_files();
    let (config, bad) = core::config::Config::load();
    if let Some(b) = &bad {
        log::error!("{b}");
    }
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
            .with_min_inner_size(frame::outer(core::config::SMALLEST, rim)),
        ..Default::default()
    };
    eframe::run_native(
        APP_ID,
        options,
        Box::new(move |cc| Ok(Box::new(ui::App::new(cc, ui::Start { config, bad: bad.or(sorry), place, look, born })))),
    )
}
