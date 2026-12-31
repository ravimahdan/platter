//! What is written after `platter` on the command line, or handed over by the
//! desktop when a folder is opened with it.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::core::config::Look;
use crate::core::servers::{self, Login};
use crate::core::trash;

/// What `--help` prints.
pub const HELP: &str = "\
Platter, a drive-first file manager

Usage: platter [options] [folder, file or address of a server]

Without a folder it opens on your drives, or in Home if you chose that in the
settings. A file is shown in its folder.

Options:
      --home        Open your home folder
      --new-window  Open another window, also if one shows this place already
      --light       Light colours, this time only
      --dark        Dark colours, this time only
  -h, --help        Show this text
  -V, --version     Show the version

Settings are in ~/.config/platter, the log is ~/.local/state/platter/log.
PLATTER_LOG=debug writes more into it.";

/// Where to begin.
#[derive(PartialEq, Default)]
#[cfg_attr(test, derive(Debug))]
pub enum Place {
    #[default]
    Drives,
    Path(PathBuf),
    Trash,
    /// On a server, which may ask for a password first.
    Server(Login),
}

/// What the command line asks for.
#[derive(PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub enum Asked {
    Open {
        place: Place,
        look: Option<Look>,
        /// Also if a window shows this place already.
        anew: bool,
        /// Look like the window it was opened from, which tells how
        /// (`looks.rs`). Not in the help, as nobody types this.
        follow: bool,
        /// What it cannot open, to be said in the window.
        sorry: Option<String>,
    },
    Help,
    Version,
    /// An option that does not exist.
    Unknown(String),
}

/// Paths may hold any bytes, so they are never turned into text.
pub fn read(args: impl IntoIterator<Item = OsString>) -> Asked {
    let (mut place, mut look, mut sorry, mut options, mut anew, mut follow) =
        (Place::Drives, None, None, true, false, false);
    for a in args {
        let s = a.to_str().unwrap_or_default();
        match s {
            "--" if options => options = false,
            "--help" | "-h" if options => return Asked::Help,
            "--version" | "-V" if options => return Asked::Version,
            "--new-window" if options => anew = true,
            "--same-look" if options => follow = true,
            "--home" if options => place = Place::Path(crate::core::places::home()),
            "--dark" if options => look = Some(Look::Dark),
            "--light" if options => look = Some(Look::Light),
            _ if options && s.starts_with('-') && s.len() > 1 => return Asked::Unknown(s.into()),
            _ if s.starts_with("file://") => {
                // "file://computer/path" is allowed too; ours has no name.
                let rest = &s[7..];
                let path = rest.find('/').map_or(rest, |i| &rest[i..]);
                place = Place::Path(trash::decode(path));
            }
            _ if s.starts_with("trash:") => place = Place::Trash,
            _ if servers::knows(s) => place = Place::Server(Login::read(s)),
            _ if network(s) => {
                let scheme = s.split(':').next().unwrap_or_default();
                sorry = Some(format!("Platter cannot open “{scheme}” addresses."));
            }
            "" if a.is_empty() => {}
            _ => {
                let p = PathBuf::from(a);
                place = Place::Path(std::path::absolute(&p).unwrap_or(p));
            }
        }
    }
    Asked::Open { place, look, anew, follow, sorry }
}

/// `smb://server/share` and the like. A file may have a colon in its name too.
fn network(s: &str) -> bool {
    s.split_once("://").is_some_and(|(scheme, _)| {
        !scheme.is_empty() && scheme.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt;

    fn ask(a: &[&str]) -> Asked {
        read(a.iter().map(OsString::from))
    }
    fn place(a: &[&str]) -> Place {
        match ask(a) {
            Asked::Open { place, .. } => place,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn folders_files_and_addresses() {
        assert_eq!(place(&[]), Place::Drives);
        assert_eq!(place(&[""]), Place::Drives);
        assert_eq!(place(&["/tmp"]), Place::Path("/tmp".into()));
        assert_eq!(place(&["file:///a%20b/%C3%BC"]), Place::Path("/a b/ü".into()));
        assert_eq!(place(&["file://localhost/tmp"]), Place::Path("/tmp".into()));
        assert_eq!(place(&["trash:///"]), Place::Trash);
        assert_eq!(place(&["--home"]), Place::Path(crate::core::places::home()));
        let here = std::env::current_dir().unwrap();
        assert_eq!(place(&["some folder"]), Place::Path(here.join("some folder")));
        assert_eq!(place(&["--", "-odd"]), Place::Path(here.join("-odd")));
        assert_eq!(place(&["a:b"]), Place::Path(here.join("a:b")));
        let odd = OsString::from_vec(b"/x/\xff".to_vec());
        assert_eq!(
            read([odd.clone()]),
            Asked::Open { place: Place::Path(odd.into()), look: None, anew: false, follow: false, sorry: None }
        );
    }

    #[test]
    fn options() {
        assert_eq!(ask(&["-h"]), Asked::Help);
        assert_eq!(ask(&["/tmp", "--version"]), Asked::Version);
        assert_eq!(ask(&["--nonsense"]), Asked::Unknown("--nonsense".into()));
        let Asked::Open { look, .. } = ask(&["--light", "/tmp"]) else { panic!() };
        assert_eq!(look, Some(Look::Light));
        let Asked::Open { look, follow, .. } = ask(&["--same-look", "--dark", "/tmp"]) else { panic!() };
        assert!(follow && look == Some(Look::Dark));
    }

    #[test]
    fn addresses_of_servers_and_others() {
        let Place::Server(l) = place(&["smb://user:secret@server/share"]) else { panic!() };
        assert_eq!((l.address.as_str(), l.user.as_str()), ("smb://server/share", "user"));
        let Asked::Open { place, sorry, .. } = ask(&["https://user:secret@server/share"]) else { panic!() };
        assert_eq!(place, Place::Drives);
        let said = sorry.unwrap();
        assert!(said.contains("“https”") && !said.contains("secret"), "{said}");
    }
}
