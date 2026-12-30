//! The program: reads what it was started with, then opens the window.

use platter::args::{self, Asked};

fn main() -> eframe::Result {
    let born = std::time::Instant::now();
    match args::read(std::env::args_os().skip(1)) {
        Asked::Open { place, look, anew, follow, sorry } => {
            if !anew && look.is_none() && sorry.is_none() && platter::shown_already(&place) {
                return Ok(());
            }
            platter::open(place, look, follow, sorry, born)
        }
        Asked::Help => {
            println!("{}", args::HELP);
            Ok(())
        }
        Asked::Version => {
            println!("platter {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Asked::Unknown(o) => {
            eprintln!("platter: there is no option {o}. \"platter --help\" shows them all.");
            std::process::exit(2);
        }
    }
}
