//! Archives: looking inside, unpacking and making them.
//!
//! ZIP, 7z and TAR with its usual compressions are read and written here,
//! inside the app. Everything else, RAR above all, is read by a program that is
//! installed for it, if there is one.
//!
//! An archive may come from anywhere, so nothing in it is trusted: see
//! [`unpack`] for how names, links, sizes and rights are handled.

pub mod list;
pub mod pack;
pub mod unpack;

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;

use super::ops::Progress;

/// A password. Never printed, not even while debugging.
#[derive(Clone, PartialEq, Default)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret")
    }
}

/// What an archive can be made as.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Zip,
    SevenZ,
    TarGz,
    TarXz,
    TarZst,
    TarBz2,
    Tar,
}

impl Format {
    /// All that can be made, in the order they are offered.
    pub const ALL: [Format; 7] =
        [Format::Zip, Format::SevenZ, Format::TarGz, Format::TarXz, Format::TarZst, Format::TarBz2, Format::Tar];

    /// What the name of such an archive ends with.
    pub fn ending(self) -> &'static str {
        match self {
            Format::Zip => ".zip",
            Format::SevenZ => ".7z",
            Format::TarGz => ".tar.gz",
            Format::TarXz => ".tar.xz",
            Format::TarZst => ".tar.zst",
            Format::TarBz2 => ".tar.bz2",
            Format::Tar => ".tar",
        }
    }

    /// What it is good for, in a few words.
    pub fn about(self) -> &'static str {
        match self {
            Format::Zip => "Opens everywhere, also on Windows and Mac.",
            Format::SevenZ => "Small, and can hide its contents behind a password. Needs 7-Zip on other computers.",
            Format::TarGz => "Usual on Linux. Keeps rights and links.",
            Format::TarXz => "Smaller than tar.gz, but takes much longer to make.",
            Format::TarZst => "The fastest, and smaller than tar.gz. Needs a system that is not too old.",
            Format::TarBz2 => "An older format, for programs that ask for it.",
            Format::Tar => "Not made smaller, only put together.",
        }
    }

    /// Can it be locked with a password?
    pub fn takes_password(self) -> bool {
        matches!(self, Format::Zip | Format::SevenZ)
    }
    /// Does it make files smaller at all?
    pub fn compresses(self) -> bool {
        self != Format::Tar
    }
}

/// How much time to spend on making it small.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Level {
    Fast,
    #[default]
    Normal,
    Small,
}

/// How a stream of bytes is compressed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stream {
    Plain,
    Gz,
    Bz2,
    Xz,
    Zst,
}

/// What a file is, going by its contents and not by its name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Zip,
    SevenZ,
    Tar(Stream),
    /// One compressed file, such as `notes.txt.gz`.
    Single(Stream),
    /// Something a separate program may be able to read.
    Other,
}

/// Memory an archive may ask for while it is unpacked, in KiB. A small file
/// can claim to need gigabytes.
fn memory_limit() -> u32 {
    let free = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("MemAvailable:")?.trim().strip_suffix(" kB")?.trim().parse::<u64>().ok())
        })
        .unwrap_or(1 << 20);
    (free / 2).clamp(96 << 10, 2 << 20) as u32
}

/// Undo the compression of a stream.
fn decoder<'a, R: Read + 'a>(r: R, s: Stream) -> io::Result<Box<dyn Read + 'a>> {
    let r = BufReader::with_capacity(256 << 10, r);
    Ok(match s {
        Stream::Plain => Box::new(r),
        Stream::Gz => Box::new(flate2::bufread::MultiGzDecoder::new(r)),
        Stream::Bz2 => Box::new(bzip2::bufread::MultiBzDecoder::new(r)),
        Stream::Xz => Box::new(lzma_rust2::XzReader::new_mem_limit(r, true, memory_limit())),
        Stream::Zst => Box::new(zstd::Decoder::with_buffer(r)?),
    })
}

/// Is this the first block of a TAR? Its checksum says so.
fn is_tar(block: &[u8]) -> bool {
    if block.len() < 512 {
        return false;
    }
    let field = &block[148..156];
    let Some(want) =
        std::str::from_utf8(field).ok().and_then(|s| u64::from_str_radix(s.trim_matches([' ', '\0']), 8).ok())
    else {
        return false;
    };
    let sum: u64 =
        block[..512].iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { u64::from(*b) }).sum();
    sum == want
}

/// Read as much as fits, also if it comes in small pieces.
fn fill(r: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// Find out what a file is. `None`: no archive at all.
pub fn detect(path: &Path) -> io::Result<Option<Kind>> {
    // Opening a pipe would wait for somebody to write into it.
    if !std::fs::metadata(path)?.is_file() {
        return Ok(None);
    }
    let mut f = File::open(path)?;
    let mut head = [0u8; 512];
    let n = fill(&mut f, &mut head)?;
    let head = &head[..n];
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let ends = |l: &[&str]| l.iter().any(|e| name.ends_with(e));
    let stream = match head {
        [b'P', b'K', 3, 4, ..] | [b'P', b'K', 5, 6, ..] | [b'P', b'K', 7, 8, ..] => return Ok(Some(Kind::Zip)),
        [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C, ..] => return Ok(Some(Kind::SevenZ)),
        [0x1F, 0x8B, ..] => Stream::Gz,
        [b'B', b'Z', b'h', b'1'..=b'9', ..] => Stream::Bz2,
        [0xFD, b'7', b'z', b'X', b'Z', 0, ..] => Stream::Xz,
        [0x28, 0xB5, 0x2F, 0xFD, ..] => Stream::Zst,
        _ if is_tar(head) => return Ok(Some(Kind::Tar(Stream::Plain))),
        // Nothing in it: only the zeros that end every TAR.
        _ if n == 512 && head.iter().all(|b| *b == 0) && name.ends_with(".tar") => {
            return Ok(Some(Kind::Tar(Stream::Plain)));
        }
        [b'R', b'a', b'r', b'!', 0x1A, 7, ..] => return Ok(Some(Kind::Other)),
        _ if ends(&[
            ".rar",
            ".cab",
            ".iso",
            ".img",
            ".arj",
            ".lzh",
            ".lha",
            ".cpio",
            ".deb",
            ".rpm",
            ".wim",
            ".dmg",
            ".lzma",
            ".lz",
            ".lz4",
            ".z",
            ".ar",
            ".a",
            ".squashfs",
            ".snap",
            ".appimage",
            ".msi",
        ]) && n > 0 =>
        {
            return Ok(Some(Kind::Other));
        }
        // The start of a ZIP can also be a program that unpacks it.
        [b'M', b'Z', ..] | [0x7F, b'E', b'L', b'F', ..] | [b'#', b'!', ..] => {
            return Ok(zip::ZipArchive::new(BufReader::new(f)).is_ok().then_some(Kind::Zip));
        }
        _ => return Ok(None),
    };
    f.seek(SeekFrom::Start(0))?;
    // A damaged stream still counts as what its name says it is.
    let named = name.contains(".tar.") || ends(&[".tgz", ".tbz", ".tbz2", ".txz", ".tzst"]);
    let mut first = [0u8; 512];
    let tar = match decoder(f, stream).and_then(|mut d| fill(&mut *d, &mut first)) {
        Ok(k) => is_tar(&first[..k]) || (named && first[..k].iter().all(|b| *b == 0)),
        Err(_) => named,
    };
    Ok(Some(if tar { Kind::Tar(stream) } else { Kind::Single(stream) }))
}

/// `photos.tar.gz` -> `photos`: the name for what comes out of it.
pub fn stem(name: &str) -> &str {
    let lower = name.to_ascii_lowercase();
    let cut = |e: &str| lower.strip_suffix(e).filter(|s| !s.is_empty()).map(str::len);
    let two = [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tar.lz", ".tar.lzma", ".tar.lz4", ".tar.z", ".user.js"]
        .iter()
        .find_map(|e| cut(e));
    let n = two.or_else(|| lower.rfind('.').filter(|i| *i > 0)).unwrap_or(name.len());
    // Lower case only changes ASCII here, so the places are the same.
    &name[..n]
}

/// Does the name look like an archive? For the menu, which must not wait for
/// a drive.
pub fn looks_like_one(name: &str) -> bool {
    use super::kinds::{Class, classify};
    classify(name.as_bytes()) == Class::Archive
}

/// The archive while it is read. Counts, and stops when the user says so.
struct Meter<'a> {
    file: File,
    progress: &'a Progress,
}

pub(crate) const STOPPED: &str = "stopped by the user";

impl Read for Meter<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.progress.cancelled() {
            return Err(io::Error::other(STOPPED));
        }
        let n = self.file.read(buf)?;
        self.progress.done_bytes.fetch_add(n as u64, Relaxed);
        Ok(n)
    }
}

impl Seek for Meter<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

/// Seconds since 1970 for a date and time on the clock of this computer, as
/// ZIP writes them.
fn from_clock(d: zip::DateTime) -> Option<i64> {
    // SAFETY: `tm` is a plain struct for which all zeros is valid, and
    // `mktime` only reads and writes the one it is given.
    let t = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        tm.tm_year = i32::from(d.year()) - 1900;
        tm.tm_mon = i32::from(d.month()) - 1;
        tm.tm_mday = i32::from(d.day());
        tm.tm_hour = i32::from(d.hour());
        tm.tm_min = i32::from(d.minute());
        tm.tm_sec = i32::from(d.second());
        tm.tm_isdst = -1;
        libc::mktime(&mut tm)
    };
    (t != -1).then_some(t as i64)
}

fn to_clock(secs: i64) -> Option<zip::DateTime> {
    // SAFETY: as above; `localtime_r` writes only to the struct it is given.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let t = secs as libc::time_t;
        if libc::localtime_r(&t, &mut tm).is_null() {
            return None;
        }
        tm
    };
    let small = |v: i32| u8::try_from(v).ok();
    zip::DateTime::from_date_and_time(
        u16::try_from(tm.tm_year + 1900).ok()?,
        small(tm.tm_mon + 1)?,
        small(tm.tm_mday)?,
        small(tm.tm_hour)?,
        small(tm.tm_min)?,
        small(tm.tm_sec.min(59))?,
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_without_its_endings() {
        for (a, b) in [
            ("a.zip", "a"),
            ("a.tar.gz", "a"),
            ("A.TAR.XZ", "A"),
            ("my.notes.txt.gz", "my.notes.txt"),
            (".zip", ".zip"),
            ("a", "a"),
            ("über.7z", "über"),
            ("İ.zip", "İ"),
            (".tar.gz", ".tar"),
        ] {
            assert_eq!(stem(a), b);
        }
    }

    #[test]
    fn tells_archives_by_their_contents() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("x.zip");
        for (bytes, want) in [
            (&b""[..], None),
            (b"no archive", None),
            (b"PK\x03\x04 cut off", Some(Kind::Zip)),
            (b"7z\xBC\xAF\x27\x1C", Some(Kind::SevenZ)),
            (b"Rar!\x1a\x07\x00", Some(Kind::Other)),
            (b"\x1f\x8b broken", Some(Kind::Single(Stream::Gz))),
            (b"\x89PNG\r\n", None),
        ] {
            std::fs::write(&p, bytes).unwrap();
            assert_eq!(detect(&p).unwrap(), want, "{bytes:?}");
        }
        assert_eq!(detect(d.path()).unwrap(), None);
        assert!(detect(&d.path().join("not there")).is_err());
    }

    #[test]
    fn clock_times_go_there_and_back() {
        for t in [1_700_000_000, 951_782_400, 1_751_500_000] {
            assert_eq!(from_clock(to_clock(t).unwrap()), Some(t));
        }
        assert!(to_clock(0).is_none(), "ZIP begins in 1980");
    }
}
