//! One window for one place. Somebody who starts Platter for a folder that a
//! window shows already gets that window, and not a second one like it.
//!
//! Every window listens at a socket in a folder that only its user can open.

use std::io::{self, Read, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::sync;

/// What a window shows: a folder, or `None` for the drives.
pub type Shown = Arc<Mutex<Option<Option<PathBuf>>>>;

/// A window that is busy or hangs must not keep a new one from opening.
const PATIENCE: Duration = Duration::from_millis(400);

fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?).join("platter")).filter(|p| p.is_absolute())
}

/// The drives are an empty text, as no path is.
fn words(place: Option<&Path>) -> &[u8] {
    place.map_or(b"", |p| p.as_os_str().as_bytes())
}

/// Bring the window that shows this place to the front. `false` if there is
/// none, or if it does not answer. `token`: what a desktop with Wayland gives to a
/// program that the user has started, and wants to see before a window comes up.
pub fn show(place: Option<&Path>, token: Option<&str>) -> bool {
    folder().is_some_and(|d| show_in(&d, place, token))
}

fn show_in(dir: &Path, place: Option<&Path>, token: Option<&str>) -> bool {
    let ask = |at: &Path| -> io::Result<bool> {
        let mut s = UnixStream::connect(at)?;
        s.set_read_timeout(Some(PATIENCE))?;
        s.set_write_timeout(Some(PATIENCE))?;
        s.write_all(words(place))?;
        // No path has a zero in it.
        if let Some(t) = token {
            s.write_all(&[b"\0", t.as_bytes()].concat())?;
        }
        s.shutdown(std::net::Shutdown::Write)?;
        let mut b = [0];
        s.read_exact(&mut b)?;
        Ok(b == *b"y")
    };
    std::fs::read_dir(dir).into_iter().flatten().flatten().any(|e| match ask(&e.path()) {
        Ok(yes) => yes,
        Err(e2) => {
            if e2.kind() == io::ErrorKind::ConnectionRefused {
                // Its window has ended without taking it away.
                let _ = std::fs::remove_file(e.path());
            }
            false
        }
    })
}

/// Answer others from now on. `front` brings this window to the front, with the
/// token if there is one, and says whether it could.
pub fn listen(shown: Shown, front: impl Fn(Option<&str>) -> bool + Send + 'static) {
    if let Some(d) = folder()
        && let Err(e) = listen_in(&d, shown, front)
    {
        log::warn!("other windows cannot find this one: {}", e.kind());
    }
}

fn listen_in(dir: &Path, shown: Shown, front: impl Fn(Option<&str>) -> bool + Send + 'static) -> io::Result<()> {
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let at = dir.join(std::process::id().to_string());
    // From an earlier program that had the same number.
    let _ = std::fs::remove_file(&at);
    let l = UnixListener::bind(at)?;
    let answer = move |mut s: UnixStream| -> io::Result<()> {
        s.set_read_timeout(Some(PATIENCE))?;
        s.set_write_timeout(Some(PATIENCE))?;
        let mut b = Vec::new();
        Read::by_ref(&mut s).take(8192).read_to_end(&mut b)?;
        let token = b.iter().position(|c| *c == 0).map(|k| b.split_off(k).split_off(1));
        let token = token.and_then(|t| String::from_utf8(t).ok());
        let wanted = Some(PathBuf::from(std::ffi::OsString::from_vec(b))).filter(|p| !p.as_os_str().is_empty());
        let here = *sync::lock(&shown) == Some(wanted);
        s.write_all(if here && front(token.as_deref()) { b"y" } else { b"n" })
    };
    let _ = sync::spawn("single", move || {
        for s in l.incoming().flatten() {
            let _ = answer(s);
        }
    });
    Ok(())
}

/// Take the socket away when the window closes.
pub fn end() {
    if let Some(d) = folder() {
        let _ = std::fs::remove_file(d.join(std::process::id().to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    #[test]
    fn only_the_window_that_shows_it_answers() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("platter");
        assert!(!show_in(&d, None, None), "there is no window");
        let (shown, n): (Shown, _) = (Arc::default(), Arc::new(AtomicUsize::new(0)));
        let k = n.clone();
        listen_in(&d, shown.clone(), move |_| k.fetch_add(1, Relaxed) < 2).unwrap();
        assert!(!show_in(&d, None, None), "it does not show anything yet");
        *sync::lock(&shown) = Some(None);
        assert!(show_in(&d, None, None));
        assert!(!show_in(&d, Some(Path::new("/a")), None));
        *sync::lock(&shown) = Some(Some("/a".into()));
        assert!(show_in(&d, Some(Path::new("/a/")), None) && !show_in(&d, None, None));
        assert!(!show_in(&d, Some(Path::new("/a")), None), "it cannot come to the front");
        assert_eq!(n.load(Relaxed), 3);
    }

    /// On Wayland nothing comes to the front without one.
    #[test]
    fn the_word_of_the_desktop_arrives() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("platter");
        let shown: Shown = Arc::new(Mutex::new(Some(Some("/a b".into()))));
        listen_in(&d, shown, |t| t == Some("gnome-shell/Nemo/1-2_TIME3")).unwrap();
        let at = Some(Path::new("/a b"));
        assert!(show_in(&d, at, Some("gnome-shell/Nemo/1-2_TIME3")));
        assert!(!show_in(&d, at, None) && !show_in(&d, at, Some("")));
        assert!(!show_in(&d, None, Some("gnome-shell/Nemo/1-2_TIME3")));
    }

    #[test]
    fn what_a_window_left_behind_is_taken_away() {
        let t = tempfile::tempdir().unwrap();
        let at = t.path().join("1");
        drop(UnixListener::bind(&at).unwrap());
        assert!(!show_in(t.path(), None, None) && !at.exists());
    }
}
