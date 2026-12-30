//! Thumbnails, shared with other file managers through `~/.cache/thumbnails`.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex};

use super::kinds::{Class, classify};
use super::unfinished::{new_file, temp_name};
use super::{proc, sync};

/// Of a thumbnail: "large" in the specification.
pub const SIZE: u32 = 256;
/// The longest side of a picture shown in the large preview.
pub const LARGE: u32 = 1800;

/// Width, height and RGBA pixels.
pub type Pixels = (u32, u32, Vec<u8>);

/// A finished thumbnail.
pub struct Thumb {
    pub path: PathBuf,
    pub mtime: i64,
    /// `None` if there is nothing to show.
    pub image: Option<Pixels>,
}

/// Is there a picture to be had of a file like this?
pub fn wanted(name: &[u8], size: u64) -> bool {
    match classify(name) {
        Class::Image => size > 0 && size < 200_000_000,
        Class::Video | Class::Pdf => size > 0,
        _ => false,
    }
}

/// `file:///home/me/a%20b.png`, encoded the way GLib does it, since the name
/// of the cached file is the MD5 of this text.
pub fn uri(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut s = String::from("file://");
    for &b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.~!$&'()*+,;=:@".contains(&b) {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

fn cached(file: &Path, mtime: i64) -> Option<Pixels> {
    let f = std::io::BufReader::new(std::fs::File::open(file).ok()?);
    let mut dec = png::Decoder::new(f);
    dec.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut r = dec.read_info().ok()?;
    // Out of date unless the recorded time matches the file.
    let stamp = r.info().uncompressed_latin1_text.iter().find(|t| t.keyword == "Thumb::MTime")?.text.clone();
    if stamp.split('.').next()?.parse::<i64>().ok()? != mtime {
        return None;
    }
    // Anyone may write there; ours are 256 pixels wide.
    let mut buf = vec![0; r.output_buffer_size().filter(|n| *n <= 16 << 20)?];
    let info = r.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::GrayscaleAlpha => buf.as_chunks().0.iter().flat_map(|&[l, a]| [l, l, l, a]).collect(),
        png::ColorType::Rgb => buf.as_chunks().0.iter().flat_map(|&[r, g, b]| [r, g, b, 255]).collect(),
        _ => return None,
    };
    Some((info.width, info.height, rgba))
}

fn store(file: &Path, uri: &str, mtime: i64, (w, h, px): &Pixels) -> Option<()> {
    let dir = file.parent()?;
    std::fs::create_dir_all(dir).ok()?;
    let tmp = temp_name(file);
    let id = new_file(&tmp, 0o600, |f| {
        let mut enc = png::Encoder::new(std::io::BufWriter::new(f), *w, *h);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        enc.add_text_chunk("Thumb::URI".into(), uri.into())?;
        enc.add_text_chunk("Thumb::MTime".into(), mtime.to_string())?;
        let mut wr = enc.write_header()?;
        wr.write_image_data(px)?;
        Ok(wr.finish()?)
    })
    .ok()?;
    if std::fs::rename(&tmp, file).is_ok() {
        return Some(());
    }
    // Only what was made here, whatever else has that name by now.
    if id.still_at(&tmp).unwrap_or(false) {
        let _ = std::fs::remove_file(&tmp);
    }
    None
}

/// The most memory one picture may take while it is unpacked: enough for
/// 100 million pixels. A file of a few bytes can claim to be far larger.
const MOST: u64 = 400 << 20;

/// `None` if a picture is too large to be shown. Several threads unpack
/// pictures, but only one at a time a really large one.
fn room(bytes: u64) -> Option<Option<std::sync::MutexGuard<'static, ()>>> {
    static LARGE_ONE: Mutex<()> = Mutex::new(());
    (bytes <= MOST).then(|| (bytes > 64 << 20).then(|| sync::lock(&LARGE_ONE)))
}

/// Decode a picture, turned the right way up, no larger than `max` a side.
pub fn decode(path: &Path, max: u32) -> Option<Pixels> {
    use image::ImageDecoder;
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg") || e.eq_ignore_ascii_case("svgz")) {
        return super::icontheme::svg(path, max.min(1200));
    }
    if let Some(p) = scaled_jpeg(path, max) {
        return Some(p);
    }
    let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let mut dec = reader.into_decoder().ok()?;
    let turn = dec.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let _one = room(dec.total_bytes())?;
    finish(image::DynamicImage::from_decoder(dec).ok()?, turn, max)
}

fn finish(mut img: image::DynamicImage, turn: image::metadata::Orientation, max: u32) -> Option<Pixels> {
    if img.width() > max || img.height() > max {
        img = img.thumbnail(max, max);
    }
    img.apply_orientation(turn);
    let img = img.into_rgba8();
    Some((img.width(), img.height(), img.into_raw()))
}

type Jpeg = jpeg_decoder::Decoder<std::io::BufReader<std::fs::File>>;

fn jpeg(path: &Path) -> Option<(Jpeg, jpeg_decoder::ImageInfo)> {
    use std::io::{BufRead, BufReader};
    let mut f = BufReader::with_capacity(64 * 1024, std::fs::File::open(path).ok()?);
    if !f.fill_buf().ok()?.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut d = jpeg_decoder::Decoder::new(f);
    d.read_info().ok()?;
    let i = d.info()?;
    Some((d, i))
}

fn turned(d: &Jpeg) -> image::metadata::Orientation {
    d.exif_data()
        .and_then(image::metadata::Orientation::from_exif_chunk)
        .unwrap_or(image::metadata::Orientation::NoTransforms)
}

/// A JPEG can be unpacked at a half, a quarter or an eighth of its size, which
/// takes far less time than unpacking all of it and then making it smaller.
fn scaled_jpeg(path: &Path, max: u32) -> Option<Pixels> {
    let (mut d, i) = jpeg(path)?;
    let long = i.width.max(i.height) as u32;
    if long < max * 2 {
        return None;
    }
    // Keep the shape: ask for both sides, not for a square.
    let side = |v: u16| (v as u32 * max / long).max(1) as u16;
    let (w, h) = d.scale(side(i.width), side(i.height)).ok()?;
    // One that is sent in several passes is kept whole until the last.
    let whole = u64::from(i.width) * u64::from(i.height) * 6;
    let _one = room(if i.coding_process == jpeg_decoder::CodingProcess::DctProgressive { whole } else { whole / 16 })?;
    let turn = turned(&d);
    let px = d.decode().ok()?;
    let (w, h) = (w as u32, h as u32);
    let img = match i.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => image::DynamicImage::ImageRgb8(image::RgbImage::from_raw(w, h, px)?),
        jpeg_decoder::PixelFormat::L8 => image::DynamicImage::ImageLuma8(image::GrayImage::from_raw(w, h, px)?),
        _ => return None,
    };
    finish(img, turn, max)
}

/// Cameras put a tiny copy of the photo at the start of the file.
fn camera_thumb(exif: &[u8]) -> Option<&[u8]> {
    let little = exif.starts_with(b"II");
    let u16_at = |o: usize| {
        exif.get(o..o + 2)
            .map(|b| if little { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) } as usize)
    };
    let u32_at = |o: usize| {
        exif.get(o..o + 4).map(|b| if little { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) } as usize)
    };
    let main = u32_at(4)?;
    // The second list of tags describes the tiny copy.
    let second = u32_at(main + 2 + u16_at(main)? * 12)?;
    let (mut start, mut len) = (0, 0);
    for k in 0..u16_at(second).filter(|_| second > 0)? {
        let tag = second + 2 + k * 12;
        match u16_at(tag)? {
            0x0201 => start = u32_at(tag + 8)?,
            0x0202 => len = u32_at(tag + 8)?,
            _ => {}
        }
    }
    exif.get(start..start.checked_add(len)?).filter(|b| b.starts_with(&[0xff, 0xd8]))
}

/// Something small that is ready at once, to show while the rest is loading.
pub fn quick(path: &Path) -> Option<Pixels> {
    let mtime = std::fs::metadata(path).ok()?.mtime();
    if let Some(i) = cached(&cache_file(&uri(path)), mtime) {
        return Some(i);
    }
    let (d, i) = jpeg(path)?;
    // Small enough to be there in a moment anyway.
    if i.width as u32 * (i.height as u32) < 4_000_000 {
        return None;
    }
    let tiny = image::load_from_memory_with_format(camera_thumb(d.exif_data()?)?, image::ImageFormat::Jpeg).ok()?;
    // Often it has black bars, because it does not have the shape of the photo.
    let (w, h) = (tiny.width(), tiny.height());
    let (iw, ih) = (i.width as u32, i.height as u32);
    let (cw, ch) = if w * ih > h * iw { ((h * iw / ih).max(1), h) } else { (w, (w * ih / iw).max(1)) };
    finish(tiny.crop_imm((w - cw) / 2, (h - ch) / 2, cw, ch), turned(&d), SIZE)
}

/// The best picture of a file for a large view.
pub fn large(path: &Path) -> Option<Pixels> {
    match classify(path.file_name()?.as_encoded_bytes()) {
        Class::Image => decode(path, LARGE).or_else(|| super::media::still(path, LARGE)),
        Class::Video => external(path, Class::Video, 1280),
        Class::Pdf => external(path, Class::Pdf, 1600),
        _ => None,
    }
}

/// Drawn by another program, which hands the picture over without a file.
fn external(path: &Path, class: Class, size: u32) -> Option<Pixels> {
    let size_arg = size.to_string();
    if class == Class::Pdf {
        // Not packed: packing and unpacking would take longer than drawing.
        let mut c = Command::new("pdftoppm");
        c.args(["-singlefile", "-f", "1", "-l", "1", "-scale-to", &size_arg]).arg(path);
        return proc::run(&mut c, proc::LONG).ok().filter(|s| s.ok()).and_then(|s| ppm(&s.out));
    }
    // JPEG, as packing a PNG would take longer than finding the picture.
    let mut c = Command::new("ffmpegthumbnailer");
    c.args(["-c", "jpeg", "-q", "9", "-s", &size_arg, "-i"]).arg(path).args(["-o", "-"]);
    let s = proc::run(&mut c, proc::LONG).ok().filter(|s| s.ok())?;
    let img = image::load_from_memory_with_format(&s.out, image::ImageFormat::Jpeg).ok()?;
    finish(img, image::metadata::Orientation::NoTransforms, size)
}

/// `P6 width height 255`, then three bytes a pixel.
pub(super) fn ppm(b: &[u8]) -> Option<Pixels> {
    let mut at = 0;
    let mut word = || {
        while b.get(at)?.is_ascii_whitespace() {
            at += 1;
        }
        let from = at;
        while !b.get(at)?.is_ascii_whitespace() {
            at += 1;
        }
        std::str::from_utf8(&b[from..at]).ok()
    };
    let (kind, w, h, top) = (word()?, word()?.parse::<u32>().ok()?, word()?.parse::<u32>().ok()?, word()?);
    let bytes = (w as usize).checked_mul(h as usize)?.checked_mul(3)?;
    let px = b.get(at + 1..)?.get(..bytes)?;
    (kind == "P6" && top == "255" && bytes > 0)
        .then(|| (w, h, px.as_chunks().0.iter().flat_map(|&[r, g, b]| [r, g, b, 255]).collect()))
}

fn cache_root() -> PathBuf {
    super::places::cache_dir().join("thumbnails")
}

fn cache_file(uri: &str) -> PathBuf {
    cache_root().join("large").join(format!("{:x}.png", md5::compute(uri)))
}

/// Take it from the cache, or draw it and put it there.
pub fn make(path: &Path) -> Thumb {
    let meta = std::fs::metadata(path);
    let mtime = meta.as_ref().map_or(0, |m| m.mtime());
    let none = Thumb { path: path.into(), mtime, image: None };
    // A thumbnail of a thumbnail would fill the cache with copies of itself.
    if meta.is_err() || path.starts_with(cache_root()) {
        return none;
    }
    let uri = uri(path);
    let file = cache_file(&uri);
    if let Some(img) = cached(&file, mtime) {
        return Thumb { image: Some(img), ..none };
    }
    let class = classify(path.file_name().unwrap_or_default().as_encoded_bytes());
    let image = sync::shielded("thumbnail", || match class {
        Class::Image => decode(path, SIZE).or_else(|| super::media::still(path, SIZE)),
        Class::Video | Class::Pdf => external(path, class, SIZE),
        _ => None,
    })
    .flatten();
    if let Some(i) = &image {
        store(&file, &uri, mtime, i);
    }
    Thumb { image, ..none }
}

/// Worker threads that take the newest request first, so what is on screen now
/// is done before what has already scrolled past.
pub struct Maker {
    queue: Arc<(Mutex<Vec<PathBuf>>, Condvar)>,
}

impl Maker {
    /// `done` is called from the threads.
    pub fn start(done: impl Fn(Thumb) + Send + Sync + 'static) -> Self {
        let queue: Arc<(Mutex<Vec<PathBuf>>, Condvar)> = Default::default();
        let done = Arc::new(done);
        let n = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(2, 8);
        for i in 0..n {
            let (q, done) = (queue.clone(), done.clone());
            let _ = sync::spawn(&format!("thumb-{i}"), move || {
                loop {
                    done(make(&sync::next(&q, Vec::pop)));
                }
            });
        }
        Self { queue }
    }

    /// Ask for one.
    pub fn ask(&self, path: PathBuf) {
        sync::lock(&self.queue.0).push(path);
        self.queue.1.notify_one();
    }

    /// Forget requests that have not been started. Returns them.
    pub fn clear(&self) -> Vec<PathBuf> {
        std::mem::take(&mut *sync::lock(&self.queue.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_matches_glib() {
        assert_eq!(uri(Path::new("/a b/(1)#ü.png")), "file:///a%20b/(1)%23%C3%BC.png");
    }

    #[test]
    fn cache_round_trip_checks_the_date() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("t.png");
        let img = (2, 1, vec![255, 0, 0, 255, 0, 255, 0, 128]);
        store(&f, "file:///x", 42, &img).unwrap();
        assert_eq!(cached(&f, 42), Some(img));
        assert_eq!(cached(&f, 43), None);
    }

    #[test]
    fn large_photos_keep_their_shape_and_direction() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.jpg");
        // Left half red, right half blue.
        let img =
            image::RgbImage::from_fn(1600, 800, |x, _| image::Rgb(if x < 800 { [230, 20, 20] } else { [20, 20, 230] }));
        img.save(&f).unwrap();
        let (w, h, px) = decode(&f, 200).unwrap();
        assert_eq!((w, h), (200, 100));
        assert!(px[0] > 200 && px[(199 * 4) + 2] > 200);
        // The same photo, marked by the camera as lying on its side.
        let raw = std::fs::read(&f).unwrap();
        let mut exif =
            b"\xff\xe1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0".to_vec();
        exif.splice(0..0, [0xff, 0xd8]);
        exif.extend(&raw[2..]);
        std::fs::write(&f, exif).unwrap();
        let (w, h, px) = decode(&f, 200).unwrap();
        assert_eq!((w, h), (100, 200));
        assert!(px[0] > 200 && px[px.len() - 2] > 200);
    }

    #[test]
    fn finds_the_copy_a_camera_puts_in() {
        let jpg = [0xff, 0xd8, 1, 2, 3];
        let mut e = b"II*\0\x08\0\0\0\0\0\x0e\0\0\0\x02\0".to_vec();
        for (tag, v) in [(0x0201u16, 44u32), (0x0202, 5)] {
            e.extend(tag.to_le_bytes());
            e.extend([4, 0, 1, 0, 0, 0]);
            e.extend(v.to_le_bytes());
        }
        e.extend([0; 4]);
        e.extend(jpg);
        assert_eq!(camera_thumb(&e), Some(&jpg[..]));
        for cut in 0..e.len() {
            assert!(camera_thumb(&e[..cut]).is_none());
        }
    }

    #[test]
    fn reads_plain_pixels() {
        assert_eq!(ppm(b"P6\n2 1\n255\nabcdef"), Some((2, 1, b"abc\xffdef\xff".to_vec())));
        assert_eq!(ppm(b"P6\n2 1\n255\nabc"), None);
        assert_eq!(ppm(b"P6\n4294967295 4294967295\n255\nabc"), None);
        assert_eq!(ppm(b"P6\n0 0\n255\n"), None);
    }
}
