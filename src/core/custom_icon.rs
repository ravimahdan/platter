//! Icons chosen for single files and folders. Kept where Nemo and Nautilus keep
//! theirs, so an icon changed in one shows up in the others.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::{places, proc, thumbs, trash};

const FILE: &str = "metadata::custom-icon";
const NAME: &str = "metadata::custom-icon-name";

/// Asking for the icons of a folder starts a program, so first see whether
/// anything has an icon of its own at all. Most people never change one.
pub fn any() -> bool {
    let Ok(dir) = std::fs::read_dir(places::shared_data_dir().join("gvfs-metadata")) else { return false };
    let find = memchr::memmem::Finder::new(b"custom-icon");
    dir.flatten().any(|e| std::fs::read(e.path()).is_ok_and(|b| find.find(&b).is_some()))
}

/// `name<tab>size<tab>(type)<tab>key=value key=value`, where the name is a URI.
fn line(s: &str) -> Option<(OsString, String)> {
    let mut parts = s.splitn(4, '\t');
    let file = trash::decode(parts.next()?.strip_prefix("file://")?);
    let more = parts.nth(2)?;
    let value = |key: &str| {
        let at = more.find(&format!("{key}="))? + key.len() + 1;
        let v = &more[at..];
        // Up to the next key. A name of an icon has no space in it.
        let end = v.find(" metadata::").unwrap_or(v.len());
        Some(v[..end].trim()).filter(|v| !v.is_empty())
    };
    let icon = match value(FILE) {
        Some(u) => trash::decode(u.strip_prefix("file://")?).to_str()?.to_string(),
        None => value(NAME)?.to_string(),
    };
    Some((file.file_name()?.to_os_string(), icon))
}

/// The files and folders in here that have one. The icon is the full path of a
/// picture, or the name of an icon.
pub fn list(dir: &Path) -> HashMap<OsString, String> {
    let mut out = HashMap::new();
    if !any() {
        return out;
    }
    let mut c = Command::new("gio");
    c.args(["list", "-h", "-u", "-a", &format!("{FILE},{NAME}")]).arg(dir);
    if let Ok(said) = proc::run(&mut c, proc::LONG) {
        out.extend(said.text().lines().filter(|l| l.contains("custom-icon")).filter_map(line));
    }
    out
}

/// A picture, the name of an icon, or `None` for the usual one again.
pub fn set(path: &Path, icon: Option<&str>) -> Result<(), String> {
    let run = |args: &[&OsStr]| {
        let o = proc::run(Command::new("gio").arg("set").args(args), proc::SHORT).map_err(|e| e.to_string())?;
        if o.ok() { Ok(()) } else { Err(o.why()) }
    };
    let (flag, p) = (OsStr::new("-d"), path.as_os_str());
    let icon = icon.map(|i| {
        if i.starts_with('/') { (FILE, NAME, thumbs::uri(Path::new(i))) } else { (NAME, FILE, i.to_string()) }
    });
    match icon {
        Some((key, other, value)) => {
            run(&[flag, p, other.as_ref()])?;
            run(&[p, key.as_ref(), value.as_ref()])
        }
        None => run(&[flag, p, FILE.as_ref()]).and_then(|()| run(&[flag, p, NAME.as_ref()])),
    }
}

/// The same folder in the other colours the icon theme comes in: "Mint-L-Red"
/// and so on for "Mint-L". The name of each and its picture.
pub fn colours(theme: &str) -> Vec<(String, PathBuf)> {
    let all = super::icontheme::installed();
    // The longest installed name that this one starts with is the family.
    let family = all
        .iter()
        .filter(|n| theme.strip_prefix(n.as_str()).is_some_and(|r| r.starts_with('-')))
        .max_by_key(|n| n.len())
        .map_or(theme, |n| n);
    let more = format!("{family}-");
    let mut out = Vec::new();
    for n in all.iter().filter(|n| *n == family || n.starts_with(&more)) {
        let short = n.strip_prefix(&more).unwrap_or("Usual");
        if short.contains(['-', ' ']) || matches!(short, "Dark" | "Light") {
            continue;
        }
        // From the theme itself, not from one it is based on.
        let own = super::desktop::data_folders("icons").into_iter().map(|d| d.join(n));
        let Some(root) = own.into_iter().find(|d| d.is_dir()) else { continue };
        if let Some(f) = super::icontheme::own_folder(&root) {
            out.push((short.to_string(), f));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_gio_says() {
        let l = "file:///a/My%20files\t4096\t(directory)\tmetadata::custom-icon=file:///pics/a%20b.png";
        assert_eq!(line(l), Some(("My files".into(), "/pics/a b.png".into())));
        let l = "file:///a/x\t0\t(regular)\tmetadata::custom-icon-name=folder-music";
        assert_eq!(line(l), Some(("x".into(), "folder-music".into())));
        assert_eq!(line("file:///a/x\t0\t(regular)"), None);
        assert_eq!(line("file:///a/x\t0\t(regular)\tmetadata::custom-icon=http://x/y.png"), None);
    }
}
