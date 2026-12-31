//! What went wrong, for a bug report: `~/.local/state/platter/log`.
//!
//! Names of files and folders are private, so they are only ever written at
//! the levels `debug` and `trace`, which nobody gets without asking for them:
//! `PLATTER_LOG=debug platter`. Passwords are not written at all.

use std::fs::File;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use log::{Level, LevelFilter, Log, Metadata, Record};

/// Then a new file is begun. The last one is kept.
const MOST: u64 = 512 << 10;

struct Logger {
    file: Mutex<Option<(File, u64)>>,
    /// Asked for with `PLATTER_LOG`: to the terminal as well.
    loud: bool,
}

/// Where the log is.
pub fn file() -> PathBuf {
    super::places::state_dir().join("platter/log")
}

fn open() -> Option<(File, u64)> {
    let f = file();
    std::fs::create_dir_all(f.parent()?).ok()?;
    if std::fs::metadata(&f).is_ok_and(|m| m.len() > MOST) {
        let _ = std::fs::rename(&f, f.with_extension("old"));
    }
    let f = std::fs::OpenOptions::new().create(true).append(true).open(f).ok()?;
    let n = f.metadata().map_or(0, |m| m.len());
    Some((f, n))
}

/// `2026-12-30T18:04:05Z`, the same everywhere in the world.
fn stamp(t: SystemTime) -> String {
    let s = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (y, m, d) = super::dates::civil((s / 86_400).cast_signed());
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600 % 24, s / 60 % 60, s % 60)
}

impl Log for Logger {
    fn enabled(&self, m: &Metadata) -> bool {
        // Others may name files in what they say. The window library says there why
        // the window could not be opened.
        let window = m.level() == Level::Error && m.target().starts_with("eframe");
        let ours = window || m.target().starts_with("platter");
        m.level() <= log::max_level() && (ours || log::max_level() >= Level::Debug)
    }

    fn log(&self, r: &Record) {
        if !self.enabled(r.metadata()) {
            return;
        }
        let line = format!("{} {} {}: {}\n", stamp(SystemTime::now()), r.level(), r.target(), r.args());
        if self.loud {
            let _ = std::io::stderr().write_all(line.as_bytes());
        }
        let mut g = super::sync::lock(&self.file);
        if let Some((f, n)) = g.as_mut() {
            let _ = f.write_all(line.as_bytes());
            *n += line.len() as u64;
            if *n > MOST {
                *g = open();
            }
        }
    }

    fn flush(&self) {}
}

/// Begin. `PLATTER_LOG` is one of `off`, `error`, `warn`, `info`, `debug` and
/// `trace`.
pub fn start() {
    let asked = std::env::var("PLATTER_LOG").ok();
    let level = asked.as_deref().map_or(LevelFilter::Info, |v| v.parse().unwrap_or(LevelFilter::Debug));
    let file = Mutex::new(if level == LevelFilter::Off { None } else { open() });
    if log::set_boxed_logger(Box::new(Logger { file, loud: asked.is_some() })).is_ok() {
        log::set_max_level(level);
    }
    // Only the place is written down: the message may contain a name.
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| {
        let at = i.location().map_or_else(String::new, |l| format!("{}:{}", l.file(), l.line()));
        log::error!("panic in thread {} at {at}", std::thread::current().name().unwrap_or("?"));
        usual(i);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn stamps() {
        assert_eq!(stamp(UNIX_EPOCH + Duration::from_secs(1_798_653_845)), "2026-12-30T18:04:05Z");
        assert_eq!(stamp(UNIX_EPOCH + Duration::from_secs(951_782_400)), "2000-02-29T00:00:00Z");
    }
}
