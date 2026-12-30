//! What is written after `platter` on the command line, or handed over by the
//! desktop when a folder is opened with it.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::core::config::Look;
use crate::core::trash;

/// What `--help` prints.
pub const HELP: &str = "\
Platter, a drive-first file manager

Usage: platter [options] [folder or file]

Without a folder it opens on your drives. A file is shown in its folder.

Options:
      --home      Open your home folder
      --light     Light colours, this time only
      --dark      Dark colours, this time only
  -h, --help      Show this text
  -V, --version   Show the version

Settings are in ~/.config/platter, the log is ~/.local/state/platter/log.
PLATTER_LOG=debug writes more into it.";

/// Where to begin.
#[derive(Debug, PartialEq, Default)]
pub enum Place {
    #[default]
    Drives,
    Path(PathBuf),
    Trash,
}

/// What the command line asks for.
#[derive(Debug, PartialEq)]
pub enum Asked {
    Open {
        place: Place,
        look: Option<Look>,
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
    let (mut place, mut look, mut sorry, mut options) = (Place::Drives, None, None, true);
    for a in args {
        let s = a.to_str().unwrap_or_default();
        match s {
            "--" if options => options = false,
            "--help" | "-h" if options => return Asked::Help,
            "--version" | "-V" if options => return Asked::Version,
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
            _ if network(s) => {
                let scheme = s.split(':').next().unwrap_or_default();
                sorry = Some(format!(
                    "Platter cannot open “{scheme}” addresses. Connect with your desktop's file manager first; \
                     then the folder shows up here as well."
                ));
            }
            "" if a.is_empty() => {}
            _ => {
                let p = PathBuf::from(a);
                place = Place::Path(std::path::absolute(&p).unwrap_or(p));
            }
        }
    }
    Asked::Open { place, look, sorry }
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
        assert_eq!(read([odd.clone()]), Asked::Open { place: Place::Path(odd.into()), look: None, sorry: None });
    }

    #[test]
    fn options() {
        assert_eq!(ask(&["-h"]), Asked::Help);
        assert_eq!(ask(&["/tmp", "--version"]), Asked::Version);
        assert_eq!(ask(&["--nonsense"]), Asked::Unknown("--nonsense".into()));
        let Asked::Open { look, .. } = ask(&["--light", "/tmp"]) else { panic!() };
        assert_eq!(look, Some(Look::Light));
    }

    #[test]
    fn network_addresses_are_explained() {
        let Asked::Open { place, sorry, .. } = ask(&["smb://user:secret@server/share"]) else { panic!() };
        assert_eq!(place, Place::Drives);
        let said = sorry.unwrap();
        assert!(said.contains("“smb”") && !said.contains("secret"), "{said}");
    }
}
