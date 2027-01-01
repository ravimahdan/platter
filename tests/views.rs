//! The views of folders on the disk, in windows that are opened one after the other.
//! Apart from the other tests of the window, as all of these share one such file.

mod common;
#[path = "common/win.rs"]
mod win;

use eframe::egui::{Key, vec2};
use egui_kittest::kittest::Queryable;
use platter::core::config::{Config, View};
use platter::core::views::{self, Views};

use common::*;
use win::{CTRL, Win};

fn again(dir: &std::path::Path) -> Win {
    Win::with_views(Some(dir), Config::default(), Views::load(&views::file()), vec2(1100.0, 720.0))
}

/// Also if the disk was full, or something else kept them from being written.
#[test]
fn views_are_written_sooner_or_later() {
    let t = setup();
    let (one, two) = (t.path().join("one"), t.path().join("two"));
    put(&one.join("a.txt"), "x");
    put(&two.join("b.txt"), "x");
    let file = views::file();
    assert!(file.starts_with(home().ancestors().nth(2).unwrap()), "the file is the real one");
    let saved = |p: &std::path::Path| Views::load(&views::file()).get(p).map(|v| v.view);

    // While the window is open.
    let mut w = again(&one);
    w.until("the list", |w| w.sees("a.txt"));
    w.key(CTRL, Key::Num2);
    w.until("the view on the disk", |_| saved(&one) == Some(View::Icons));

    // A folder has the name of the file, so nothing can be written.
    std::fs::rename(&file, file.with_extension("old")).unwrap();
    std::fs::create_dir(&file).unwrap();
    w.visit(&two);
    w.key(CTRL, Key::Num5);
    w.until("that it is said", |w| w.h.query_all_by_label_contains("could not be saved").next().is_some());
    std::fs::remove_dir(&file).unwrap();
    std::fs::rename(file.with_extension("old"), &file).unwrap();

    // When it is closed at the latest.
    eframe::App::on_exit(w.h.state_mut(), None);
    drop(w);
    assert_eq!((saved(&one), saved(&two)), (Some(View::Icons), Some(View::Tiles)));

    let w = again(&two);
    let tiles = w.h.query_all_by_label("Tiles  (Ctrl+5)").next().unwrap();
    use egui_kittest::kittest::NodeT;
    assert_eq!(tiles.accesskit_node().toggled(), Some(eframe::egui::accesskit::Toggled::True));
}
