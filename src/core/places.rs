//! The usual folders: Home, Desktop, Downloads and so on.

use std::path::PathBuf;

/// What a folder is for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Home,
    Desktop,
    Documents,
    Downloads,
    Music,
    Pictures,
    Videos,
}

/// One of the usual folders.
#[derive(Clone, Debug)]
pub struct Place {
    pub kind: Kind,
    pub name: String,
    pub path: PathBuf,
}

/// `$HOME`.
pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| "/".into())
}

/// Is this program installed?
pub fn program(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}

/// The folder named by this variable. Relative ones do not count, as the
/// specification asks for.
fn set(key: &str) -> Option<PathBuf> {
    #[cfg(test)]
    if ["XDG_CONFIG_HOME", "XDG_DATA_HOME", "XDG_STATE_HOME", "XDG_CACHE_HOME"].contains(&key) {
        // Tests must not touch what belongs to whoever runs them.
        static OWN: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
        return Some(OWN.get_or_init(|| tempfile::tempdir().unwrap()).path().join(key));
    }
    std::env::var_os(key).map(PathBuf::from).filter(|p| p.is_absolute())
}

/// `$XDG_CONFIG_HOME`, or `~/.config`.
pub fn config_dir() -> PathBuf {
    set("XDG_CONFIG_HOME").unwrap_or_else(|| home().join(".config"))
}

/// `$XDG_DATA_HOME`, or `~/.local/share`.
pub fn data_dir() -> PathBuf {
    set("XDG_DATA_HOME").unwrap_or_else(|| home().join(".local/share"))
}

/// Does it run in the sandbox of a Flatpak?
fn in_flatpak() -> bool {
    std::path::Path::new("/.flatpak-info").is_file()
}

/// In a Flatpak the usual variables name folders that belong to the app alone.
/// What is shared with other programs is not there.
fn shared(own: PathBuf, sandboxed: bool, outside: Option<PathBuf>, usual: &str) -> PathBuf {
    if sandboxed { outside.unwrap_or_else(|| home().join(usual)) } else { own }
}

/// [`config_dir`] as other programs know it: for the bookmarks.
pub fn shared_config_dir() -> PathBuf {
    shared(config_dir(), in_flatpak(), set("HOST_XDG_CONFIG_HOME"), ".config")
}

/// [`data_dir`] as other programs know it: for the Trash.
pub fn shared_data_dir() -> PathBuf {
    shared(data_dir(), in_flatpak(), set("HOST_XDG_DATA_HOME"), ".local/share")
}

/// Where the programs of the system keep their descriptions, icons and themes:
/// `$XDG_DATA_DIRS`, or what the specification says if that is not set.
pub fn system_data_dirs() -> Vec<PathBuf> {
    let set = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
    let v: Vec<PathBuf> = set.split(':').filter(|s| s.starts_with('/')).map(PathBuf::from).collect();
    if !v.is_empty() {
        return v;
    }
    let mut v: Vec<PathBuf> =
        ["/usr/local/share", "/usr/share", "/var/lib/flatpak/exports/share"].map(PathBuf::from).into();
    v.push(data_dir().join("flatpak/exports/share"));
    v
}

/// `$XDG_CACHE_HOME`, or `~/.cache`.
pub fn cache_dir() -> PathBuf {
    set("XDG_CACHE_HOME").unwrap_or_else(|| home().join(".cache"))
}

/// `$XDG_STATE_HOME`, or `~/.local/state`.
pub fn state_dir() -> PathBuf {
    set("XDG_STATE_HOME").unwrap_or_else(|| home().join(".local/state"))
}

/// One of the folders named in `user-dirs.dirs`, which may be translated.
pub fn user_dir(key: &str, fallback: &str) -> Option<PathBuf> {
    let home = home();
    let text = std::fs::read_to_string(config_dir().join("user-dirs.dirs")).unwrap_or_default();
    let path = text
        .lines()
        .find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('=').map(|v| v.trim_matches('"').to_string()))
        .map(|v| match v.strip_prefix("$HOME") {
            Some(rest) => home.join(rest.trim_start_matches('/')),
            None => PathBuf::from(v),
        })
        .unwrap_or_else(|| home.join(fallback));
    // Switched off ones point to the home folder itself.
    (path != home).then_some(path)
}

/// Those that exist, as named in `user-dirs.dirs`.
pub fn places() -> Vec<Place> {
    let list = [
        (Kind::Desktop, "XDG_DESKTOP_DIR", "Desktop"),
        (Kind::Documents, "XDG_DOCUMENTS_DIR", "Documents"),
        (Kind::Downloads, "XDG_DOWNLOAD_DIR", "Downloads"),
        (Kind::Pictures, "XDG_PICTURES_DIR", "Pictures"),
        (Kind::Music, "XDG_MUSIC_DIR", "Music"),
        (Kind::Videos, "XDG_VIDEOS_DIR", "Videos"),
    ];
    let mut out = vec![Place { kind: Kind::Home, name: "Home".into(), path: home() }];
    for (kind, key, fallback) in list {
        if let Some(path) = user_dir(key, fallback).filter(|p| p.is_dir()) {
            let name = path.file_name().map_or_else(|| fallback.into(), |n| n.to_string_lossy().into_owned());
            out.push(Place { kind, name, path });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sandbox_does_not_hide_the_shared_folders() {
        let own = || PathBuf::from("/home/a/.var/app/x/data");
        let outside = || Some(PathBuf::from("/data/a"));
        assert_eq!(shared(own(), false, outside(), ".local/share"), own());
        assert_eq!(shared(own(), true, outside(), ".local/share"), PathBuf::from("/data/a"));
        assert_eq!(shared(own(), true, None, ".local/share"), home().join(".local/share"));
    }
}
