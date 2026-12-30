//! Playing video and audio, by way of ffmpeg.
//!
//! One ffmpeg turns the video into plain pictures at a steady rate, another one
//! hands the sound to the sound server. Pausing and jumping stop both and start
//! them again at the new place, which takes about a tenth of a second.

use super::proc;
use super::sync::lock;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// What ffprobe says about a film or a piece of music.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// In seconds; 0 if unknown.
    pub length: f64,
    pub video: Option<(u32, u32)>,
    pub fps: f64,
    pub audio: bool,
    /// A picture of the cover comes with the sound.
    pub cover: bool,
    pub title: String,
    pub artist: String,
    pub album: String,
}

/// Ask ffprobe. `None` if there is nothing to play, or no ffprobe.
pub fn probe(path: &Path) -> Option<Info> {
    let o = proc::run(
        Command::new("ffprobe").args(["-v", "error", "-show_entries", "format=duration:format_tags=title,artist,album:stream=codec_type,width,height,avg_frame_rate:stream_disposition=attached_pic"]).arg(path),
        proc::LONG,
    )
    .ok()?;
    let i = parse(&o.text());
    (i.audio || i.video.is_some()).then_some(i)
}

fn parse(text: &str) -> Info {
    let mut i = Info::default();
    let (mut kind, mut size, mut fps, mut cover) = (String::new(), (0, 0), 0.0, false);
    for l in text.lines() {
        if l == "[STREAM]" {
            (kind, size, fps, cover) = (String::new(), (0, 0), 0.0, false);
        } else if l == "[/STREAM]" {
            match kind.as_str() {
                "audio" => i.audio = true,
                "video" if cover => i.cover = true,
                "video" if i.video.is_none() => (i.video, i.fps) = (Some(size), fps),
                _ => {}
            }
        }
        let Some((k, v)) = l.split_once('=') else { continue };
        let tag = |s: &mut String| *s = v.trim().chars().take(200).collect();
        match k {
            "codec_type" => kind = v.into(),
            "width" => size.0 = v.parse().unwrap_or(0),
            "height" => size.1 = v.parse().unwrap_or(0),
            "avg_frame_rate" => {
                let (a, b) = v.split_once('/').unwrap_or((v, "1"));
                fps = a.parse::<f64>().unwrap_or(0.0) / b.parse::<f64>().unwrap_or(1.0).max(1.0);
            }
            "DISPOSITION:attached_pic" => cover = v == "1",
            "duration" => i.length = v.parse().ok().filter(|v: &f64| v.is_finite() && *v > 0.0).unwrap_or(0.0),
            "TAG:title" => tag(&mut i.title),
            "TAG:artist" => tag(&mut i.artist),
            "TAG:album" => tag(&mut i.album),
            _ => {}
        }
    }
    i
}

/// The picture of the cover that comes with a piece of music.
pub fn cover(path: &Path) -> Option<super::thumbs::Pixels> {
    still(path, 800)
}

/// The first picture ffmpeg finds in a file. Also reads kinds of photos that we
/// cannot, such as HEIC and AVIF, if this ffmpeg does.
pub fn still(path: &Path, max: u32) -> Option<super::thumbs::Pixels> {
    let scale = format!("scale='min({max},iw)':'min({max},ih)':force_original_aspect_ratio=decrease");
    let mut c = Command::new("ffmpeg");
    c.args(["-v", "error", "-nostdin", "-i"]).arg(path);
    c.args(["-an", "-frames:v", "1", "-vf", &scale, "-f", "image2pipe", "-c:v", "ppm", "-"]);
    super::thumbs::ppm(&proc::run(&mut c, proc::LONG).ok()?.out)
}

/// Width, height and RGB pixels.
pub type Frame = (usize, usize, Vec<u8>);

/// Something that is playing. It stops when it is dropped.
pub struct Player {
    from: f64,
    fps: f64,
    /// When the first picture was ready, or the sound started.
    clock: Arc<Mutex<Option<Instant>>>,
    frames: Option<mpsc::Receiver<Frame>>,
    next: Option<Frame>,
    shown: u64,
    over: bool,
    running: Arc<Mutex<Vec<Child>>>,
    stop: Arc<AtomicBool>,
}

/// How to play it.
pub struct Wish {
    pub from: f64,
    /// Never wider than this.
    pub width: u32,
    pub sound: bool,
    /// Start again at the end, for GIF pictures.
    pub again: bool,
}

/// Hands the sound to whatever plays it here. 48 kHz, two channels, 16 bits.
fn speaker(from: Stdio) -> Option<Child> {
    let mut from = Some(from);
    for (program, args) in [
        (
            "pacat",
            &[
                "--raw",
                "--format=s16le",
                "--rate=48000",
                "--channels=2",
                "--latency-msec=90",
                "--client-name=Platter",
                "--stream-name=Quick look",
            ][..],
        ),
        ("aplay", &["-q", "-t", "raw", "-f", "S16_LE", "-r", "48000", "-c", "2"]),
    ] {
        if !super::places::program(program) {
            continue;
        }
        return Command::new(program)
            .args(args)
            .stdin(from.take()?)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok();
    }
    None
}

fn sound(path: &Path, from: f64, running: &Mutex<Vec<Child>>) -> bool {
    let mut c = Command::new("ffmpeg");
    c.args(["-v", "error", "-nostdin", "-ss", &format!("{from:.3}"), "-i"])
        .arg(path)
        .args(["-vn", "-sn", "-dn", "-f", "s16le", "-ac", "2", "-ar", "48000", "-"]);
    let Ok(mut a) = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return false };
    let Some(out) = a.stdout.take() else { return false };
    let b = speaker(out.into());
    let ok = b.is_some();
    let mut r = lock(running);
    r.push(a);
    r.extend(b);
    ok
}

fn read_frame(r: &mut impl Read) -> Option<Frame> {
    // `P6`, width and height, `255`, each ended by one white space.
    let mut head = Vec::new();
    let mut gaps = 0;
    while gaps < 4 {
        let mut b = [0];
        r.read_exact(&mut b).ok()?;
        gaps += usize::from(b[0].is_ascii_whitespace());
        head.push(b[0]);
        if head.len() > 40 {
            return None;
        }
    }
    let head = String::from_utf8(head).ok()?;
    let mut w = head.split_ascii_whitespace();
    let (kind, w, h) = (w.next()?, w.next()?.parse::<usize>().ok()?, w.next()?.parse::<usize>().ok()?);
    let n = w.checked_mul(h).filter(|n| (1..=40_000_000).contains(n))?;
    if kind != "P6" {
        return None;
    }
    let mut px = vec![0; n * 3];
    r.read_exact(&mut px).ok()?;
    Some((w, h, px))
}

impl Player {
    /// `tell` is called once there is something to show.
    pub fn start(path: &Path, i: &Info, wish: Wish, tell: impl Fn() + Send + 'static) -> Option<Self> {
        let fps = if i.fps > 0.5 { i.fps.min(30.0) } else { 25.0 };
        let mut p = Self {
            from: wish.from,
            fps,
            clock: Default::default(),
            frames: None,
            next: None,
            shown: 0,
            over: false,
            running: Default::default(),
            stop: Default::default(),
        };
        let (path, from, with_sound): (PathBuf, f64, bool) = (path.into(), wish.from, wish.sound && i.audio);
        let (clock, running, stop) = (p.clock.clone(), p.running.clone(), p.stop.clone());
        if i.video.is_none() {
            if !sound(&path, from, &running) {
                return None;
            }
            *lock(&clock) = Some(Instant::now() + Duration::from_millis(150));
            tell();
            return Some(p);
        }
        let mut c = Command::new("ffmpeg");
        c.args(["-v", "error", "-nostdin"]);
        if wish.again {
            c.args(["-stream_loop", "-1"]);
        }
        let filter = format!("fps={fps:.4},scale='min({},iw)':-2:flags=bilinear", wish.width.max(64) / 2 * 2);
        c.args(["-ss", &format!("{from:.3}"), "-i"]).arg(&path).args([
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &filter,
            "-f",
            "image2pipe",
            "-c:v",
            "ppm",
            "-",
        ]);
        let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let mut out = BufReader::with_capacity(1 << 20, child.stdout.take()?);
        lock(&running).push(child);
        let (tx, rx) = mpsc::sync_channel(4);
        p.frames = Some(rx);
        super::sync::spawn("video", move || {
            let mut first = true;
            while !stop.load(Relaxed)
                && let Some(f) = read_frame(&mut out)
            {
                if std::mem::take(&mut first) {
                    // The sound takes a moment to come out of the speakers.
                    let late = if with_sound && !stop.load(Relaxed) && sound(&path, from, &running) { 150 } else { 0 };
                    *lock(&clock) = Some(Instant::now() + Duration::from_millis(late));
                    // Closed in the meantime: nobody else would stop it.
                    if stop.load(Relaxed) {
                        end(&running);
                    }
                }
                if tx.send(f).is_err() {
                    break;
                }
                tell();
            }
            drop(tx);
            tell();
        })
        .then_some(p)
    }

    /// Seconds from the start of the file.
    pub fn at(&self) -> f64 {
        let t = lock(&self.clock).map_or(0.0, |c| Instant::now().saturating_duration_since(c).as_secs_f64());
        self.from + t
    }

    /// Has it come to its end?
    pub fn over(&self) -> bool {
        self.over
    }

    /// The picture to show now, if it is not the one already shown.
    pub fn frame(&mut self) -> Option<Frame> {
        let rx = self.frames.as_ref()?;
        let due = (lock(&self.clock).as_ref()?.elapsed().as_secs_f64() * self.fps) as u64;
        let mut out = None;
        while self.shown <= due || self.shown == 0 {
            let f = match self.next.take() {
                Some(f) => f,
                None => match rx.try_recv() {
                    Ok(f) => f,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(_) => {
                        self.over = true;
                        break;
                    }
                },
            };
            self.shown += 1;
            out = Some(f);
        }
        out
    }

    /// How long until there may be another picture.
    pub fn wait(&self) -> Duration {
        let Some(c) = *lock(&self.clock) else { return Duration::from_millis(50) };
        if self.frames.is_none() {
            return Duration::from_millis(100);
        }
        (c + Duration::from_secs_f64(self.shown as f64 / self.fps))
            .saturating_duration_since(Instant::now())
            .max(Duration::from_millis(3))
    }
}

/// Stop them, without waiting until they are gone. This is called by the window,
/// and one that reads from a drive that no longer answers takes its time.
fn end(running: &Mutex<Vec<Child>>) {
    for mut c in lock(running).drain(..) {
        let _ = c.kill();
        if !matches!(c.try_wait(), Ok(Some(_))) {
            proc::leave(c);
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        self.frames = None;
        end(&self.running);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_ffprobe_says() {
        let i = parse(
            "[STREAM]\ncodec_type=video\nwidth=1920\nheight=1080\navg_frame_rate=30000/1001\nDISPOSITION:attached_pic=0\n[/STREAM]\n[STREAM]\ncodec_type=audio\navg_frame_rate=0/0\n[/STREAM]\n[FORMAT]\nduration=12.5\nTAG:title=A = B\n[/FORMAT]\n",
        );
        assert_eq!(
            (i.video, i.audio, i.cover, i.length, i.title.as_str(), i.fps.round()),
            (Some((1920, 1080)), true, false, 12.5, "A = B", 30.0)
        );
        let i = parse(
            "[STREAM]\ncodec_type=video\nwidth=500\nheight=500\nDISPOSITION:attached_pic=1\n[/STREAM]\n[STREAM]\ncodec_type=audio\n[/STREAM]\n[FORMAT]\nduration=N/A\n[/FORMAT]",
        );
        assert_eq!((i.video, i.audio, i.cover, i.length), (None, true, true, 0.0));
    }

    #[test]
    fn reads_plain_pictures() {
        let mut b: &[u8] = b"P6\n2 1\n255\nabcdefP6\n1 1\n255\nxyz";
        assert_eq!(read_frame(&mut b), Some((2, 1, b"abcdef".to_vec())));
        assert_eq!(read_frame(&mut b), Some((1, 1, b"xyz".to_vec())));
        assert_eq!(read_frame(&mut b), None);
    }

    #[test]
    fn plays_a_short_video() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.mp4");
        let made = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=320x200:rate=10:duration=1",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&f)
            .stdin(Stdio::null())
            .status();
        if !made.is_ok_and(|s| s.success()) {
            return; // No ffmpeg here.
        }
        let i = probe(&f).unwrap();
        assert_eq!((i.video, i.audio, i.length.round()), (Some((320, 200)), false, 1.0));
        let mut p = Player::start(&f, &i, Wish { from: 0.5, width: 160, sound: false, again: false }, || ()).unwrap();
        let (began, mut n) = (Instant::now(), 0);
        while !p.over() && began.elapsed().as_secs() < 10 {
            if let Some((w, h, _)) = p.frame() {
                assert_eq!((w, h), (160, 100));
                n += 1;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(p.over() && (4..=6).contains(&n), "{n} pictures");
        assert!(p.at() > 0.9);
    }
}
