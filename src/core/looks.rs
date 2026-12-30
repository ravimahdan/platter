//! How a window looks, told to one that runs as root. That one has the settings
//! and the desktop of root, so it would look like another program. It must not
//! read files of the user for this: the window it was opened from writes to it,
//! once at the start and again when something changes.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::AsFd;
use std::process::ChildStdin;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use super::config::Config;
use super::desktop::Desktop;

/// The settings that a change is told of at once.
const ALWAYS: [&str; 7] = ["look", "colours", "accent", "icons", "folder_accent", "dates", "app_size"];
/// Those that only count at the start. After that, each window has its own.
const AT_FIRST: [&str; 8] = ["view", "columns", "side", "list_size", "icon_size", "tile_size", "own_frame", "tips"];
/// More than this is no look.
const MOST: u64 = 64 << 10;

fn key(line: &str) -> &str {
    line.split_once('=').map_or("", |l| l.0.trim())
}

/// What to tell: lines as in the settings file, and some about the desktop.
pub fn text(c: &Config, d: &Desktop, first: bool) -> String {
    let told = |k: &str| ALWAYS.contains(&k) || (first && AT_FIRST.contains(&k));
    let mut s: String = c.text().lines().filter(|l| told(key(l))).flat_map(|l| [l, "\n"]).collect();
    s.push_str(&d.text());
    s
}

/// Look like that. Whatever else is said there does not count.
pub fn take(text: &str, c: &mut Config, d: &mut Desktop) {
    let new: Vec<&str> = text.lines().filter(|l| ALWAYS.contains(&key(l)) || AT_FIRST.contains(&key(l))).collect();
    let old = c.text();
    let stays = |l: &&str| !ALWAYS.contains(&key(l)) && !new.iter().any(|n| key(n) == key(l));
    let all: Vec<&str> = old.lines().filter(stays).chain(new.iter().copied()).collect();
    *c = Config::parse(&all.join("\n"));
    *d = Desktop::parse(text);
}

/// Pass on all that comes, until nobody is there any more. An empty line ends
/// each one.
pub fn tell(mut to: ChildStdin, looks: &Receiver<String>) {
    for l in looks {
        if to.write_all(format!("{}\n\n", l.trim_end()).as_bytes()).and_then(|()| to.flush()).is_err() {
            return;
        }
    }
}

fn next(from: &mut impl BufRead) -> Option<String> {
    let mut s = String::new();
    let mut from = from.take(MOST);
    loop {
        let before = s.len();
        // Cut off, or not a text.
        if from.read_line(&mut s).ok()? == 0 || !s.ends_with('\n') {
            return None;
        }
        if s[before..].trim().is_empty() {
            return Some(s);
        }
    }
}

/// What is told on the standard input: the first one, if it comes soon, and
/// those after it.
pub fn listen() -> io::Result<(Option<String>, Receiver<String>)> {
    // Programs that are started from here must not take anything away from it.
    let from = io::stdin().as_fd().try_clone_to_owned()?;
    rustix::stdio::dup2_stdin(std::fs::File::open("/dev/null")?)?;
    let mut from = BufReader::new(std::fs::File::from(from));
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new().name("looks".into()).spawn(move || {
        while let Some(l) = next(&mut from) {
            if tx.send(l).is_err() {
                return;
            }
        }
    })?;
    Ok((rx.recv_timeout(Duration::from_millis(500)).ok(), rx))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::{Icons, Look, View};
    use crate::core::dates::Dates;
    use crate::core::desktop::{Button, Palette};

    fn user() -> (Config, Desktop) {
        let c = Config {
            look: Look::Named("graphite"),
            accent: Some([1, 2, 3]),
            icons: Icons::Own,
            dates: Dates::parse("near weekday seconds"),
            app_size: 1.1,
            list_size: 36.0,
            view: View::Tiles,
            hidden: true,
            pinned: vec!["/secret".into()],
            tabs: vec!["/secret".into()],
            ..Default::default()
        };
        let d = Desktop {
            dark: true,
            palette: Some(Palette {
                base: [1; 3],
                window: [2; 3],
                text: [250; 3],
                accent: [9; 3],
                border: Some([7; 3]),
            }),
            theme: "Mint-Y Dark".into(),
            icons: "Mint-Y".into(),
            clock_24h: Some(false),
            buttons: (vec![Button::Close], vec![Button::Minimise, Button::Maximise]),
        };
        (c, d)
    }

    #[test]
    fn root_looks_like_the_user() {
        let (c, d) = user();
        let first = text(&c, &d, true);
        assert!(!first.contains("secret") && !first.contains("hidden"), "{first}");
        let (mut rc, mut rd) = (Config { pinned: vec!["/root/x".into()], ..Default::default() }, Desktop::default());
        take(&first, &mut rc, &mut rd);
        assert_eq!(rd, d);
        let want = Config { hidden: false, tabs: Vec::new(), pinned: vec!["/root/x".into()], ..c.clone() };
        assert_eq!(rc, want);
        // Later its own sizes stay, and an accent that was taken away goes.
        rc.list_size = 20.0;
        let c = Config { accent: None, look: Look::System, ..c };
        take(&text(&c, &Desktop { palette: None, ..d }, false), &mut rc, &mut rd);
        assert_eq!((rc.list_size, rc.accent, rc.look, rd.palette), (20.0, None, Look::System, None));
    }

    #[test]
    fn nothing_but_the_look_is_taken() {
        let (mut c, mut d) = (Config::default(), Desktop::default());
        take("hidden = true\npin = /x\ntab = /x\nreopen = true\nfuture = 1\nlook = \0\n=\nx", &mut c, &mut d);
        assert_eq!((c, d.palette), (Config::default(), None));
    }

    #[test]
    fn one_after_the_other_and_no_more_than_fits() {
        let mut from = &b"look = dark\na = b\n\nlook = light\n\nhalf = "[..];
        assert_eq!(next(&mut from).unwrap(), "look = dark\na = b\n\n");
        assert_eq!(next(&mut from).unwrap(), "look = light\n\n");
        assert!(next(&mut from).is_none());
        assert!(next(&mut &vec![b'x'; 1 << 20][..]).is_none());
        assert!(next(&mut &b"\xff\n\n"[..]).is_none());
    }
}
