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
/// none, or if it does not answer.
pub fn show(place: Option<&Path>) -> bool {
    folder().is_some_and(|d| show_in(&d, place))
}

fn show_in(dir: &Path, place: Option<&Path>) -> bool {
    let ask = |at: &Path| -> io::Result<bool> {
        let mut s = UnixStream::connect(at)?;
        s.set_read_timeout(Some(PATIENCE))?;
        s.set_write_timeout(Some(PATIENCE))?;
        s.write_all(words(place))?;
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

/// Answer others from now on. `front` brings this window to the front, and says
/// whether it could.
pub fn listen(shown: Shown, front: impl Fn() -> bool + Send + 'static) {
    if let Some(d) = folder()
        && let Err(e) = listen_in(&d, shown, front)
    {
        log::warn!("other windows cannot find this one: {}", e.kind());
    }
}

fn listen_in(dir: &Path, shown: Shown, front: impl Fn() -> bool + Send + 'static) -> io::Result<()> {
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
        let wanted = Some(PathBuf::from(std::ffi::OsString::from_vec(b))).filter(|p| !p.as_os_str().is_empty());
        let here = *sync::lock(&shown) == Some(wanted);
        s.write_all(if here && front() { b"y" } else { b"n" })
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
        assert!(!show_in(&d, None), "there is no window");
        let (shown, n): (Shown, _) = (Arc::default(), Arc::new(AtomicUsize::new(0)));
        let k = n.clone();
        listen_in(&d, shown.clone(), move || k.fetch_add(1, Relaxed) < 2).unwrap();
        assert!(!show_in(&d, None), "it does not show anything yet");
        *sync::lock(&shown) = Some(None);
        assert!(show_in(&d, None));
        assert!(!show_in(&d, Some(Path::new("/a"))));
        *sync::lock(&shown) = Some(Some("/a".into()));
        assert!(show_in(&d, Some(Path::new("/a/"))) && !show_in(&d, None));
        assert!(!show_in(&d, Some(Path::new("/a"))), "it cannot come to the front");
        assert_eq!(n.load(Relaxed), 3);
    }

    #[test]
    fn what_a_window_left_behind_is_taken_away() {
        let t = tempfile::tempdir().unwrap();
        let at = t.path().join("1");
        drop(UnixListener::bind(&at).unwrap());
        assert!(!show_in(t.path(), None) && !at.exists());
    }
}
