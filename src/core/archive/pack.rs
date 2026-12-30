//! Making archives.
//!
//! An archive is written under a temporary name and gets its real one when it
//! is complete and could be opened again. Files that cannot be read are
//! listed as errors; they are never put in half without a word.

use std::collections::HashSet;
use std::fs::{self, File, Metadata};
use std::io::{self, BufWriter, Read, Seek, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

use super::{Format, Kind, Level, STOPPED, Secret, detect, to_clock};
use crate::core::kinds::{Class, classify};
use crate::core::ops::{self, Failure, Op, Outcome, Phase, Progress, Undo};
use crate::core::unfinished::{NOT_OURS, Own, TempFile};

/// An archive to be made.
#[derive(Clone, Debug, PartialEq)]
pub struct Making {
    pub items: Vec<PathBuf>,
    /// The archive.
    pub to: PathBuf,
    pub format: Format,
    pub level: Level,
    pub password: Option<Secret>,
}

/// A file being read. Tells apart what went wrong here and what went wrong
/// while writing.
struct Source<'a> {
    file: File,
    left: u64,
    progress: &'a Progress,
    failed: Option<io::Error>,
    /// Give zeros for what cannot be read, where a size was already promised.
    pad: bool,
}

impl Read for Source<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.progress.cancelled() {
            return Err(io::Error::other(STOPPED));
        }
        let most = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        if most == 0 {
            return Ok(0);
        }
        let n = match self.failed.is_some() {
            true => 0,
            false => match self.file.read(&mut buf[..most]) {
                Ok(0) => {
                    self.failed = Some(io::Error::other("It became shorter while it was read"));
                    0
                }
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => return Err(e),
                Err(e) => {
                    self.failed = Some(e);
                    0
                }
            },
        };
        let n = match n {
            0 if self.pad => {
                buf[..most].fill(0);
                most
            }
            0 => return Err(io::Error::other("unreadable")),
            n => n,
        };
        self.left -= n as u64;
        self.progress.done_bytes.fetch_add(n as u64, Relaxed);
        Ok(n)
    }
}

/// One kind of archive being written.
trait Archive {
    fn folder(&mut self, name: &[u8], meta: &Metadata) -> io::Result<()>;
    fn link(&mut self, name: &[u8], target: &Path, meta: &Metadata) -> io::Result<()>;
    fn file(&mut self, name: &[u8], meta: &Metadata, data: &mut Source<'_>) -> io::Result<()>;
    /// Write the end and give the file back.
    fn finish(self: Box<Self>) -> io::Result<Own>;
    /// Promises the size of a file before its contents.
    fn sized(&self) -> bool {
        false
    }
}

struct Zip<'a> {
    z: zip::ZipWriter<BufWriter<Own>>,
    level: Level,
    password: Option<&'a str>,
}

impl<'a> Zip<'a> {
    fn options(&self, meta: &Metadata) -> zip::write::FullFileOptions<'a, 'static> {
        let mut o = zip::write::FullFileOptions::default().unix_permissions(meta.mode() & 0o777);
        if let Some(t) = to_clock(meta.mtime()) {
            o = o.last_modified_time(t);
        }
        // Exact to the second and the same in every time zone, unlike the above.
        if let Ok(t) = u32::try_from(meta.mtime())
            && let Ok(with) = o.clone().with_extended_timestamp(Some(t), None, None)
        {
            o = with;
        }
        match self.password {
            Some(p) => o.with_aes_encryption(zip::AesMode::Aes256, p),
            None => o,
        }
    }
}

impl Archive for Zip<'_> {
    fn folder(&mut self, name: &[u8], meta: &Metadata) -> io::Result<()> {
        let mut o = zip::write::SimpleFileOptions::default().unix_permissions(meta.mode() & 0o777);
        if let Some(t) = to_clock(meta.mtime()) {
            o = o.last_modified_time(t);
        }
        Ok(self.z.add_directory(utf8(name)?, o)?)
    }
    fn link(&mut self, name: &[u8], target: &Path, _: &Metadata) -> io::Result<()> {
        let to = utf8(target.as_os_str().as_bytes())?;
        Ok(self.z.add_symlink(utf8(name)?, to, zip::write::SimpleFileOptions::default())?)
    }
    fn file(&mut self, name: &[u8], meta: &Metadata, data: &mut Source<'_>) -> io::Result<()> {
        // Trying to make pictures and films smaller only takes time.
        let dense = matches!(classify(name), Class::Video | Class::Audio | Class::Archive)
            || [&b".jpg"[..], b".jpeg", b".png", b".webp", b".heic", b".gif"]
                .iter()
                .any(|e| name.to_ascii_lowercase().ends_with(e));
        let (method, level) = match self.level {
            _ if dense => (zip::CompressionMethod::Stored, None),
            Level::Fast => (zip::CompressionMethod::Deflated, Some(1)),
            Level::Normal => (zip::CompressionMethod::Deflated, Some(6)),
            Level::Small => (zip::CompressionMethod::Deflated, Some(9)),
        };
        let o = self
            .options(meta)
            .compression_method(method)
            .compression_level(level)
            .large_file(meta.len() >= 0xF000_0000);
        let name = utf8(name)?.to_string();
        self.z.start_file(name, o)?;
        if let Err(e) = io::copy(data, &mut self.z) {
            self.z.abort_file()?;
            return Err(e);
        }
        Ok(())
    }
    fn finish(self: Box<Self>) -> io::Result<Own> {
        self.z.finish()?.into_inner().map_err(|e| e.into_error())
    }
}

/// These two formats write names as text.
fn utf8(name: &[u8]) -> io::Result<&str> {
    std::str::from_utf8(name).map_err(|_| {
        io::Error::other("Its name has characters this kind of archive cannot hold. Use tar.gz, or rename it")
    })
}

struct Seven {
    z: sevenz_rust2::ArchiveWriter<BufWriter<Own>>,
    /// Small files go in together: that is much faster and gets smaller.
    small: Vec<(sevenz_rust2::ArchiveEntry, Vec<u8>)>,
    waiting: usize,
}

impl Seven {
    const SMALL: u64 = 1 << 20;
    const TOGETHER: usize = 32 << 20;

    fn entry(name: &[u8], meta: &Metadata, folder: bool) -> io::Result<sevenz_rust2::ArchiveEntry> {
        let name = utf8(name)?;
        let mut e = if folder {
            sevenz_rust2::ArchiveEntry::new_directory(name)
        } else {
            sevenz_rust2::ArchiveEntry::new_file(name)
        };
        if let Ok(t) = u64::try_from((meta.mtime() + 11_644_473_600).saturating_mul(10_000_000)) {
            e.last_modified_date = t.into();
            e.has_last_modified_date = true;
        }
        e.has_windows_attributes = true;
        e.windows_attributes =
            (if folder { 0x10 } else { 0x20 }) | 0x8000 | ((meta.mode() & (libc::S_IFMT | 0o777)) << 16);
        Ok(e)
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.small.is_empty() {
            return Ok(());
        }
        self.waiting = 0;
        let (entries, data): (Vec<_>, Vec<_>) =
            self.small.drain(..).map(|(e, d)| (e, io::Cursor::new(d).into())).unzip();
        self.z.push_archive_entries(entries, data).map(drop).map_err(seven_error)
    }

    fn add(&mut self, e: sevenz_rust2::ArchiveEntry, data: Vec<u8>) -> io::Result<()> {
        self.waiting += data.len();
        self.small.push((e, data));
        if self.waiting >= Self::TOGETHER || self.small.len() >= 4000 { self.flush() } else { Ok(()) }
    }
}

fn seven_error(e: sevenz_rust2::Error) -> io::Error {
    match e {
        sevenz_rust2::Error::Io(e, _) => e,
        e => io::Error::other(e.to_string()),
    }
}

impl Archive for Seven {
    fn folder(&mut self, name: &[u8], meta: &Metadata) -> io::Result<()> {
        let e = Self::entry(name, meta, true)?;
        self.z.push_archive_entry::<&[u8]>(e, None).map(drop).map_err(seven_error)
    }
    fn link(&mut self, name: &[u8], target: &Path, meta: &Metadata) -> io::Result<()> {
        // As 7-Zip does it: the contents say where it points to.
        self.add(Self::entry(name, meta, false)?, target.as_os_str().as_bytes().to_vec())
    }
    fn file(&mut self, name: &[u8], meta: &Metadata, data: &mut Source<'_>) -> io::Result<()> {
        let e = Self::entry(name, meta, false)?;
        if meta.len() == 0 {
            return self.z.push_archive_entry::<&[u8]>(e, None).map(drop).map_err(seven_error);
        }
        if meta.len() <= Self::SMALL {
            let mut all = Vec::with_capacity(meta.len() as usize);
            data.read_to_end(&mut all)?;
            return self.add(e, all);
        }
        self.flush()?;
        self.z.push_archive_entry(e, Some(data)).map(drop).map_err(seven_error)
    }
    fn finish(mut self: Box<Self>) -> io::Result<Own> {
        self.flush()?;
        self.z.finish()?.into_inner().map_err(|e| e.into_error())
    }
}

/// What the TAR goes through on its way to the drive.
enum Press {
    Plain(BufWriter<Own>),
    Gz(Box<flate2::write::GzEncoder<BufWriter<Own>>>),
    Bz2(Box<bzip2::write::BzEncoder<BufWriter<Own>>>),
    Xz(Box<lzma_rust2::XzWriterMt<BufWriter<Own>>>),
    Zst(Box<zstd::Encoder<'static, BufWriter<Own>>>),
}

impl Write for Press {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match self {
            Press::Plain(w) => w.write(b),
            Press::Gz(w) => w.write(b),
            Press::Bz2(w) => w.write(b),
            Press::Xz(w) => w.write(b),
            Press::Zst(w) => w.write(b),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Press {
    fn new(f: Own, format: Format, level: Level) -> io::Result<Self> {
        let w = BufWriter::with_capacity(256 << 10, f);
        let of = |fast, normal, small| match level {
            Level::Fast => fast,
            Level::Normal => normal,
            Level::Small => small,
        };
        Ok(match format {
            Format::TarGz => {
                Press::Gz(Box::new(flate2::write::GzEncoder::new(w, flate2::Compression::new(of(1, 6, 9)))))
            }
            Format::TarBz2 => {
                Press::Bz2(Box::new(bzip2::write::BzEncoder::new(w, bzip2::Compression::new(of(1, 6, 9)))))
            }
            Format::TarXz => {
                let mut o = lzma_rust2::XzOptions::with_preset(of(1, 6, 9));
                o.set_block_size(std::num::NonZeroU64::new(24 << 20));
                Press::Xz(Box::new(lzma_rust2::XzWriterMt::new(w, o, threads())?))
            }
            Format::TarZst => {
                let mut e = zstd::Encoder::new(w, of(1, 3, 19).cast_signed())?;
                e.include_checksum(true)?;
                e.multithread(threads())?;
                Press::Zst(Box::new(e))
            }
            _ => Press::Plain(w),
        })
    }

    fn end(self) -> io::Result<Own> {
        let w = match self {
            Press::Plain(w) => w,
            Press::Gz(w) => w.finish()?,
            Press::Bz2(w) => w.finish()?,
            Press::Xz(w) => w.finish()?,
            Press::Zst(w) => w.finish()?,
        };
        w.into_inner().map_err(|e| e.into_error())
    }
}

/// Leaves room for everything else the computer is doing.
fn threads() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 8)) as u32
}

struct Tar(tar::Builder<Press>);

impl Archive for Tar {
    fn folder(&mut self, name: &[u8], meta: &Metadata) -> io::Result<()> {
        let mut h = tar::Header::new_gnu();
        h.set_metadata(meta);
        self.0.append_data(&mut h, path(name), io::empty())
    }
    fn link(&mut self, name: &[u8], target: &Path, meta: &Metadata) -> io::Result<()> {
        let mut h = tar::Header::new_gnu();
        h.set_metadata(meta);
        h.set_entry_type(tar::EntryType::Symlink);
        h.set_size(0);
        self.0.append_link(&mut h, path(name), target)
    }
    fn file(&mut self, name: &[u8], meta: &Metadata, data: &mut Source<'_>) -> io::Result<()> {
        let mut h = tar::Header::new_gnu();
        h.set_metadata(meta);
        h.set_size(data.left);
        self.0.append_data(&mut h, path(name), data)
    }
    fn finish(self: Box<Self>) -> io::Result<Own> {
        self.0.into_inner()?.end()
    }
    fn sized(&self) -> bool {
        true
    }
}

fn path(name: &[u8]) -> PathBuf {
    std::ffi::OsString::from_vec(name.to_vec()).into()
}

struct Packer<'a> {
    progress: &'a Progress,
    archive: Box<dyn Archive + 'a>,
    /// The archive itself, which may be in a folder that goes into it.
    myself: (u64, u64),
    errors: Vec<Failure>,
    added: u64,
}

/// Nothing more can be written.
struct Broken(io::Error);

impl Packer<'_> {
    fn add(&mut self, p: &Path, name: Vec<u8>) -> Result<(), Broken> {
        if self.progress.cancelled() {
            return Err(Broken(io::Error::other(STOPPED)));
        }
        let meta = match fs::symlink_metadata(p) {
            Ok(m) => m,
            Err(e) => return self.skip(p, ops::why(&e)),
        };
        if (meta.dev(), meta.ino()) == self.myself {
            return Ok(());
        }
        self.progress.say(p);
        let kind = meta.file_type();
        let r = if kind.is_dir() {
            // First, so that it is there even if it cannot be read.
            self.archive.folder(&name, &meta)
        } else if kind.is_symlink() {
            fs::read_link(p).and_then(|t| self.archive.link(&name, &t, &meta))
        } else if kind.is_file() {
            return self.file(p, &name, &meta);
        } else {
            let what = if kind.is_fifo() || kind.is_socket() { "a connection between programs" } else { "a device" };
            return self.skip(p, format!("It is {what}, not a file, so it was left out"));
        };
        self.check(p, r)?;
        self.progress.done_items.fetch_add(1, Relaxed);
        if !kind.is_dir() {
            return Ok(());
        }
        let list = match fs::read_dir(p) {
            Ok(l) => l,
            Err(e) => return self.skip(p, format!("What is inside cannot be read: {}", ops::why(&e))),
        };
        let mut inside = Vec::new();
        for e in list {
            match e {
                Ok(e) => inside.push(e.file_name()),
                Err(e) => self.skip(p, format!("What is inside cannot be read completely: {}", ops::why(&e)))?,
            }
        }
        inside.sort();
        for n in inside {
            self.add(&p.join(&n), [&name[..], b"/", n.as_bytes()].concat())?;
        }
        Ok(())
    }

    fn file(&mut self, p: &Path, name: &[u8], meta: &Metadata) -> Result<(), Broken> {
        // Not waiting, should it have become a pipe since it was looked at.
        let flags = rustix::fs::OFlags::RDONLY
            | rustix::fs::OFlags::CLOEXEC
            | rustix::fs::OFlags::NOFOLLOW
            | rustix::fs::OFlags::NONBLOCK;
        let file = match rustix::fs::open(p, flags, rustix::fs::Mode::empty()) {
            Ok(f) => File::from(f),
            Err(e) => {
                self.progress.done_bytes.fetch_add(meta.len(), Relaxed);
                return self.skip(p, ops::why(&e.into()));
            }
        };
        let mut s = Source { file, left: meta.len(), progress: self.progress, failed: None, pad: self.archive.sized() };
        let r = self.archive.file(name, meta, &mut s);
        // Whatever happened, its share of the work is over.
        self.progress.done_bytes.fetch_add(s.left, Relaxed);
        if let Some(e) = s.failed {
            if let Err(e) = r
                && ops::is_full(&e)
            {
                return Err(Broken(e));
            }
            let rest = if self.archive.sized() {
                ". What the archive has of it cannot be used"
            } else {
                ", so it is not in the archive"
            };
            return self.skip(p, format!("{}{rest}", ops::explain(&e)));
        }
        self.check(p, r)?;
        self.progress.done_items.fetch_add(1, Relaxed);
        Ok(())
    }

    fn skip(&mut self, p: &Path, msg: String) -> Result<(), Broken> {
        self.errors.push((p.into(), msg));
        Ok(())
    }

    /// Names the format cannot hold are left out. Everything else means that
    /// the archive cannot be written.
    fn check(&mut self, p: &Path, r: io::Result<()>) -> Result<(), Broken> {
        match r {
            Ok(()) => {
                self.added += 1;
                Ok(())
            }
            Err(e) if e.raw_os_error().is_none() && e.to_string().starts_with("Its name") => {
                self.skip(p, e.to_string())
            }
            Err(e) => Err(Broken(e)),
        }
    }
}

/// Make the archive. Nothing is left behind unless it is complete.
pub(in crate::core) fn pack(m: Making, progress: &Progress, flush: bool) -> Outcome {
    let dir = m.to.parent().unwrap_or(Path::new("/")).to_path_buf();
    let again = |m: &Making| Some(Box::new(Op::Pack(m.clone())));
    if let Err(msg) = ops::can_write(&dir) {
        let mut o = Outcome::failed(&dir, msg);
        o.again = again(&m);
        return o;
    }
    for p in &m.items {
        if let Ok(meta) = fs::symlink_metadata(p) {
            // The holes in a file are read like the rest of it.
            ops::each_file(p, &meta, progress, &mut |m| {
                progress.total_bytes.fetch_add(m.len(), Relaxed);
            });
        }
    }
    if progress.cancelled() {
        return Outcome { cancelled: true, ..Outcome::default() };
    }
    progress.set(Phase::Working);
    // Removed again unless it gets its real name.
    let (mut temp, r) = match TempFile::new(&m.to) {
        Ok((file, t)) => {
            let r = write(&m, file, &t.path, progress);
            (Some(t), r)
        }
        Err(e) => (None, Err(e)),
    };
    let mut out = Outcome::default();
    match r {
        _ if progress.cancelled() => out.cancelled = true,
        Err(e) => {
            let msg = if ops::is_full(&e) {
                "The drive is full. The unfinished archive was removed".into()
            } else {
                ops::explain(&e)
            };
            out.errors.push((m.to.clone(), msg));
            out.again = again(&m);
        }
        Ok((errors, 0)) => {
            out.errors = errors;
            if out.errors.is_empty() {
                out.errors.push((m.to.clone(), "There is nothing to put into it".into()));
            }
        }
        Ok((errors, _)) => {
            out.errors = errors;
            progress.say(&m.to);
            if flush {
                progress.set(Phase::Flushing);
            }
            let Some(t) = &temp else { return out };
            match ops::publish(&t.path, &t.id, &m.to) {
                Err(e) => out.errors.push((m.to.clone(), ops::explain(&e))),
                Ok((at, id)) => {
                    if let Some(t) = temp.take() {
                        t.done();
                    }
                    let mut undo = Undo { label: "Compress".into(), ..Undo::default() };
                    undo.made(at.clone(), id);
                    out.undo = Some(undo);
                    out.results.push(at);
                }
            }
        }
    }
    if let Some(Ok(Some(kept))) = temp.map(TempFile::remove) {
        out.errors.push((kept, NOT_OURS.into()));
    }
    out
}

fn write(m: &Making, file: Own, temp: &Path, progress: &Progress) -> io::Result<(Vec<Failure>, u64)> {
    use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
    let meta = file.metadata()?;
    let password = m.password.as_ref().filter(|p| !p.0.is_empty() && m.format.takes_password());
    let archive: Box<dyn Archive + '_> = match m.format {
        Format::Zip => Box::new(Zip {
            z: zip::ZipWriter::new(BufWriter::with_capacity(256 << 10, file)).set_auto_large_file(),
            level: m.level,
            password: password.map(|p| p.0.as_str()),
        }),
        Format::SevenZ => {
            let mut z =
                sevenz_rust2::ArchiveWriter::new(BufWriter::with_capacity(256 << 10, file)).map_err(seven_error)?;
            let level = match m.level {
                Level::Fast => 1,
                Level::Normal => 5,
                Level::Small => 9,
            };
            let mut how = Vec::new();
            if let Some(p) = password {
                how.push(AesEncoderOptions::new(p.0.as_str().into()).into());
            }
            how.push(Lzma2Options::from_level_mt(level, threads(), 32 << 20).into());
            z.set_content_methods(how);
            Box::new(Seven { z, small: Vec::new(), waiting: 0 })
        }
        f => Box::new(Tar(tar::Builder::new(Press::new(file, f, m.level)?))),
    };
    let mut p = Packer { progress, archive, myself: (meta.dev(), meta.ino()), errors: Vec::new(), added: 0 };
    let mut names: HashSet<Vec<u8>> = HashSet::new();
    for item in &m.items {
        let name = item.file_name().unwrap_or(item.as_os_str()).as_bytes().to_vec();
        // Found in different folders, two files can have the same name.
        let mut unique = name.clone();
        let mut n = 2;
        while !names.insert(unique.clone()) {
            let cut = memchr::memrchr(b'.', &name).filter(|i| *i > 0).unwrap_or(name.len());
            unique = [&name[..cut], format!("_{n}").as_bytes(), &name[cut..]].concat();
            n += 1;
        }
        p.add(item, unique).map_err(|b| b.0)?;
    }
    let Packer { archive, errors, added, .. } = p;
    let mut file = archive.finish()?;
    if progress.cancelled() {
        return Err(io::Error::other(STOPPED));
    }
    // Everything is really on the drive, and it can be opened.
    file.flush()?;
    file.sync_all()?;
    file.rewind()?;
    let bad = || io::Error::other("The archive could not be read back, so it was removed. The drive may be damaged");
    let good = match m.format {
        Format::Zip => zip::ZipArchive::new(io::BufReader::new(file)).is_ok_and(|z| z.len() as u64 == added),
        Format::SevenZ => {
            let pw = password.map_or_else(sevenz_rust2::Password::empty, |p| p.0.as_str().into());
            sevenz_rust2::ArchiveReader::new(file, pw).is_ok_and(|z| z.archive().files.len() as u64 == added)
        }
        _ => added == 0 || matches!(detect(temp), Ok(Some(Kind::Tar(_)))),
    };
    if good { Ok((errors, added)) } else { Err(bad()) }
}
