//! The files that were used last, from the list that the desktop's programs share:
//! `recently-used.xbel`. What is opened here is added to it, as Nemo does.
//!
//! The list belongs to other programs as well. So it is never written anew from
//! what was understood of it: only the lines about one file are touched.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use rustix::fs::FileType;

use super::listing::{BROKEN, Entry, Listing, open_dir};
use super::{apps, dates, files, fmt, places, sync, thumbs, trash};

/// More than anyone looks back.
const LIMIT: usize = 500;

/// Show what is known by then.
const SOON: Duration = Duration::from_millis(300);
/// A disk that was asleep has answered by then.
const PATIENCE: Duration = Duration::from_secs(10);

const EMPTY: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>
<xbel version=\"1.0\"
      xmlns:bookmark=\"http://www.freedesktop.org/standards/desktop-bookmarks\"
      xmlns:mime=\"http://www.freedesktop.org/standards/shared-mime-info\"
>
</xbel>
";

/// The list that the desktop's programs share.
pub fn file() -> PathBuf {
    places::shared_data_dir().join("recently-used.xbel")
}

/// Where each file of the list is described: the part from `<bookmark ` to its end.
fn marks(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let start = at + text[at..].find("<bookmark ")?;
        let tag = start + text[start..].find('>')? + 1;
        // One with nothing inside may end right there.
        let end = if text[..tag].ends_with("/>") { tag } else { tag + text[tag..].find("</bookmark>")? };
        at = end;
        Some((start, &text[start..end]))
    })
}

/// Where the value of an attribute is, in the first tag of a part.
fn value(part: &str, key: &str) -> Option<std::ops::Range<usize>> {
    let tag = &part[..part.find('>')?];
    let start = tag.find(&format!(" {key}=\""))? + key.len() + 3;
    Some(start..start + tag[start..].find('"')?)
}

fn plain(s: &str) -> String {
    let s = s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"");
    s.replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

fn escaped(s: &str) -> String {
    let s = s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    s.replace('"', "&quot;").replace('\'', "&apos;")
}

/// `2026-12-21T18:21:45.950302Z`, or with the distance from UTC instead of the `Z`:
/// `+05:30`, `+0530` or `+05`.
fn seconds(s: &str) -> Option<i64> {
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    // Counted from 1 March, so that a leap day comes last: see `dates::civil`.
    let y = if m <= 2 { y - 1 } else { y };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * ((m + 9) % 12) + 2) / 5 + d - 1 - 719_468;
    let there = days * 86_400 + n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?;
    let rest = s.get(19..)?;
    let Some(at) = rest.find(['+', '-']) else { return Some(there) };
    let digits = rest[at + 1..].replace(':', "");
    let n = |r: std::ops::Range<usize>| digits.get(r)?.parse::<i64>().ok();
    let ahead = n(0..2)? * 3600 + if digits.len() > 2 { n(2..4)? * 60 } else { 0 };
    Some(if rest[at..].starts_with('-') { there + ahead } else { there - ahead })
}

fn stamp(t: i64) -> String {
    let (y, m, d) = dates::civil(t.div_euclid(86_400));
    let s = t.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60)
}

/// The files of the list and when each was used, the last one first.
fn parse(text: &str) -> Vec<(PathBuf, i64)> {
    let mut v: Vec<_> = marks(text)
        // Meant for the program alone that noted it.
        .filter(|(_, m)| !m.contains("<bookmark:private"))
        .filter_map(|(_, m)| {
            let path = trash::decode(plain(&m[value(m, "href")?]).strip_prefix("file://")?);
            // Some programs only keep one of the two up to date.
            let used = ["modified", "visited"].into_iter().filter_map(|k| seconds(&m[value(m, k)?])).max()?;
            path.is_absolute().then_some((path, used))
        })
        .collect();
    v.sort_by_key(|f| std::cmp::Reverse(f.1));
    v
}

/// What a folder says about the files of the list that are in it, each with its place
/// in the list.
fn look(dir: &Path, files: Vec<(usize, OsString, i64)>) -> Vec<(usize, Entry)> {
    let Ok(fd) = open_dir(dir) else { return Vec::new() };
    let look = |(at, name, used): (usize, OsString, i64)| {
        let mut e = Entry::from_bytes(name.as_bytes(), FileType::RegularFile, 0);
        e.stat(&fd);
        e.atime = used;
        // Without rights and type it is not there any more.
        (e.mode != 0 && !e.has(BROKEN) && !e.is_dir()).then_some((at, e))
    };
    files.into_iter().filter_map(look).collect()
}

/// The files that were used last and are still there. When that was is in `atime`.
///
/// They can be on many drives, and one that does not answer must not hide the others.
/// So each folder is looked at by itself, and `partial` gets what is known if some
/// take long.
pub fn list(file: &Path, partial: impl FnOnce(Listing)) -> Listing {
    /// Folders that are being looked at. One that hangs is not asked again and again.
    static ASKED: Mutex<BTreeMap<PathBuf, Instant>> = Mutex::new(BTreeMap::new());
    let start = Instant::now();
    let mut out = Listing { complete: true, ..Default::default() };
    let text = match files::read(file) {
        Ok(t) => t,
        Err(e) => {
            out.error = Some(format!("The list of recent files could not be read: {e}"));
            return out;
        }
    };
    let mut dirs: BTreeMap<PathBuf, Vec<_>> = BTreeMap::new();
    // Some of them will not be there any more.
    for (at, (path, used)) in parse(&text).into_iter().take(2 * LIMIT).enumerate() {
        if let (Some(dir), Some(name)) = (path.parent(), path.file_name()) {
            dirs.entry(dir.into()).or_default().push((at, name.to_os_string(), used));
        }
    }
    let (tx, rx) = mpsc::channel();
    let mut waiting = 0;
    for (dir, files) in dirs {
        let n = out.dirs.len() as u32;
        out.dirs.push(dir.clone());
        if sync::lock(&ASKED).get(&dir).is_some_and(|t| t.elapsed() > PATIENCE) {
            continue;
        }
        let tx = tx.clone();
        waiting += usize::from(sync::spawn("recent", move || {
            sync::lock(&ASKED).entry(dir.clone()).or_insert_with(Instant::now);
            let found = look(&dir, files);
            sync::lock(&ASKED).remove(&dir);
            let _ = tx.send((n, found));
        }));
    }
    let mut found: Vec<(usize, Entry)> = Vec::new();
    let put = |out: &mut Listing, found: &mut Vec<(usize, Entry)>| {
        found.sort_by_key(|f| f.0);
        out.entries = found.iter().take(LIMIT).map(|f| f.1.clone()).collect();
        out.took = start.elapsed();
    };
    let mut partial = Some(partial);
    while waiting > 0 {
        let limit = if partial.is_some() { SOON } else { PATIENCE };
        match rx.recv_timeout(limit.saturating_sub(start.elapsed())) {
            Ok((dir, l)) => {
                waiting -= 1;
                found.extend(l.into_iter().map(|(at, e)| (at, Entry { dir, ..e })));
            }
            Err(_) => {
                let Some(partial) = partial.take() else {
                    log::warn!("recent files: {waiting} folders did not answer");
                    break;
                };
                if !found.is_empty() {
                    let mut l = out.clone();
                    put(&mut l, &mut found);
                    partial(Listing { complete: false, ..l });
                }
            }
        }
    }
    put(&mut out, &mut found);
    out
}

/// The text with this file as the one used last. `None` if it is no such list.
fn with(text: &str, path: &Path, now: &str) -> Option<String> {
    let mut text = if text.trim().is_empty() { EMPTY.to_string() } else { text.to_string() };
    let known = marks(&text).find(|(_, m)| {
        value(m, "href").is_some_and(|r| plain(&m[r]).strip_prefix("file://").is_some_and(|u| trash::decode(u) == path))
    });
    if let Some((start, m)) = known {
        let mut at: Vec<_> = ["modified", "visited"].into_iter().filter_map(|k| value(m, k)).collect();
        // From the end, so that the other place stays where it is.
        at.sort_by_key(|r| std::cmp::Reverse(r.start));
        for r in at {
            text.replace_range(start + r.start..start + r.end, now);
        }
        return Some(text);
    }
    let end = text.rfind("</xbel>")?;
    let uri = escaped(&thumbs::uri(path));
    let mime = escaped(&apps::mime(path).unwrap_or_else(|| "application/octet-stream".into()));
    let new = format!(
        "  <bookmark href=\"{uri}\" added=\"{now}\" modified=\"{now}\" visited=\"{now}\">
    <info>
      <metadata owner=\"http://freedesktop.org\">
        <mime:mime-type type=\"{mime}\"/>
        <bookmark:applications>
          <bookmark:application name=\"Platter\" exec=\"&apos;platter %u&apos;\" modified=\"{now}\" count=\"1\"/>
        </bookmark:applications>
      </metadata>
    </info>
  </bookmark>
"
    );
    text.insert_str(end, &new);
    Some(text)
}

/// Note that these files have just been opened. Folders are left out.
pub fn add(file: &Path, paths: &[PathBuf]) -> io::Result<()> {
    static ONE: Mutex<()> = Mutex::new(());
    // Before it is locked: on a drive that does not answer this never ends.
    let paths: Vec<_> = paths.iter().filter(|p| p.is_absolute() && p.is_file()).collect();
    if paths.is_empty() {
        return Ok(());
    }
    let _one = sync::lock(&ONE);
    let old = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            // Nobody else's business, so closed to others from the start.
            use std::os::unix::fs::OpenOptionsExt;
            std::fs::create_dir_all(file.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
            std::fs::OpenOptions::new().append(true).create(true).mode(0o600).open(file)?;
            String::new()
        }
        // Unreadable is not the same as empty: writing now would wipe it.
        Err(e) => return Err(e),
    };
    let now = stamp(fmt::now());
    let mut new = old.clone();
    for p in paths {
        new = with(&new, p, &now).ok_or(io::ErrorKind::InvalidData)?;
    }
    if new != old { files::write(file, new.as_bytes()) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(path: &Path, modified: &str, visited: &str, more: &str) -> String {
        format!(
            "  <bookmark href=\"{}\" added=\"2020-01-01T00:00:00Z\" modified=\"{modified}\" visited=\"{visited}\">\n    <info>{more}</info>\n  </bookmark>\n",
            escaped(&thumbs::uri(path))
        )
    }

    #[test]
    fn times_round_trip() {
        assert_eq!(seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(seconds("2000-02-29T12:00:01.5Z"), Some(951_825_601));
        for t in [0, 951_782_400, 1_780_000_000, 1_798_761_599] {
            assert_eq!(seconds(&stamp(t)), Some(t));
        }
        assert_eq!(seconds("yesterday"), None);
    }

    #[test]
    fn times_of_other_zones() {
        let utc = seconds("2026-01-01T00:00:00Z");
        assert_eq!(utc, Some(1_767_225_600));
        for s in [
            "2026-01-01T05:30:00+05:30",
            "2026-01-01T05:30:00.123456+0530",
            "2026-01-01T05:00:00+05",
            "2025-12-31T20:30:00.5-03:30",
            "2026-01-01T00:00:00",
        ] {
            assert_eq!(seconds(s), utc, "{s}");
        }
        assert_eq!(seconds("2026-01-01T00:00:00+x"), None);
    }

    #[test]
    fn an_entry_with_nothing_inside_does_not_hide_the_next() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        for n in ["one", "two"] {
            std::fs::write(p(n), "x").unwrap();
        }
        let t = "2021-01-01T00:00:00Z";
        let one = format!("<bookmark href=\"{}\" modified=\"{t}\" visited=\"{t}\"/>", thumbs::uri(&p("one")));
        let two = mark(&p("two"), "2022-01-01T00:00:00Z", t, "");
        let f = p("list");
        std::fs::write(&f, EMPTY.replace("</xbel>", &format!("{one}{two}</xbel>"))).unwrap();
        let names = || list(&f, |_| {}).entries.iter().map(|e| e.name.to_string()).collect::<Vec<_>>();
        assert_eq!(names(), ["two", "one"]);
        // Each is found again, and not added a second time.
        add(&f, &[p("two")]).unwrap();
        assert!(std::fs::read_to_string(&f).unwrap().contains(&one));
        add(&f, &[p("one")]).unwrap();
        assert_eq!(marks(&std::fs::read_to_string(&f).unwrap()).count(), 2);
        assert_eq!(names().len(), 2);
    }

    #[test]
    fn lists_what_is_there_with_the_last_one_first() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        std::fs::create_dir(p("folder")).unwrap();
        for n in ["old.txt", "a & 'b' ü.txt", "secret.txt", "folder/new.txt"] {
            std::fs::write(p(n), "x").unwrap();
        }
        let t = |y| format!("{y}-01-01T00:00:00.123456Z");
        let list_of = EMPTY.replace(
            "</xbel>",
            &[
                mark(&p("old.txt"), &t(2021), &t(2020), ""),
                // Only one of its two dates is new.
                mark(&p("a & 'b' ü.txt"), &t(2020), &t(2023), ""),
                mark(&p("folder/new.txt"), &t(2024), &t(2020), ""),
                mark(&p("secret.txt"), &t(2025), &t(2025), "<bookmark:private/>"),
                mark(&p("gone.txt"), &t(2025), &t(2025), ""),
                mark(&p("folder"), &t(2025), &t(2025), ""),
                "</xbel>".into(),
            ]
            .concat(),
        );
        let f = p("list");
        std::fs::write(&f, list_of).unwrap();
        let l = list(&f, |_| {});
        let got: Vec<_> = (0..l.entries.len()).map(|i| l.path_of(i)).collect();
        assert_eq!(got, [p("folder/new.txt"), p("a & 'b' ü.txt"), p("old.txt")]);
        assert_eq!(l.entries[1].atime, seconds(&t(2023)).unwrap());
        // None yet is no error.
        let none = list(&p("none"), |_| {});
        assert!(none.error.is_none() && none.entries.is_empty());
    }

    #[test]
    fn adds_a_file_and_leaves_the_others_alone() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        for n in ["a.txt", "b & c.txt"] {
            std::fs::write(p(n), "x").unwrap();
        }
        let f = p("data/list");
        add(&f, &[p("a.txt"), p("b & c.txt"), d.path().into(), p("gone")]).unwrap();
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(list(&f, |_| {}).entries.len(), 2);
        // What others wrote stays as it is, byte for byte.
        let other = mark(&p("other"), "2021-01-01T00:00:00Z", "2021-01-01T00:00:00Z", "<x:y z=\"1\"/>");
        let old = mark(&p("a.txt"), "2021-01-01T00:00:00Z", "2022-01-01T00:00:00Z", "<x:mine/>");
        std::fs::write(&f, EMPTY.replace("</xbel>", &format!("{other}{old}</xbel>"))).unwrap();
        add(&f, &[p("a.txt")]).unwrap();
        let text = std::fs::read_to_string(&f).unwrap();
        assert!(text.contains(&other) && text.contains("<x:mine/>"));
        assert_eq!(marks(&text).count(), 2);
        assert!(fmt::now() - parse(&text)[0].1 < 60);
        // Something else, or damaged: hands off.
        for odd in [&b"no list"[..], b"\xff\xfe"] {
            std::fs::write(&f, odd).unwrap();
            assert!(add(&f, &[p("a.txt")]).is_err());
            assert_eq!(std::fs::read(&f).unwrap(), odd);
        }
    }
}
