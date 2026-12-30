//! Pictures, documents and texts that are damaged or were made to do harm.
//! Looking at a folder must never end the app, whatever is in it.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use platter::core::textfile::TextFile;
use platter::core::{custom_icon, icontheme, listing, media, pages, thumbs};

fn picture(f: image::ImageFormat) -> Vec<u8> {
    let i = image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([x as u8 * 4, y as u8 * 5, 90]));
    let mut b = std::io::Cursor::new(Vec::new());
    let i = image::DynamicImage::ImageRgb8(i);
    // The only kind an icon can have.
    let i = if f == image::ImageFormat::Ico { i.into_rgba8().into() } else { i };
    i.write_to(&mut b, f).unwrap();
    b.into_inner()
}

const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><g transform="scale(2)"><path d="M1 1L20 20Z" fill="#f00"/><text x="1" y="9">a</text></g></svg>"##;

fn look(p: &Path) {
    thumbs::decode(p, 256);
    thumbs::quick(p);
    icontheme::render(p, 48);
    let _ = listing::count(p);
}

#[test]
fn pictures_changed_at_random() {
    use image::ImageFormat as F;
    let d = tempfile::tempdir().unwrap();
    let mut all: Vec<(&str, Vec<u8>)> = [
        ("png", F::Png),
        ("jpg", F::Jpeg),
        ("gif", F::Gif),
        ("webp", F::WebP),
        ("bmp", F::Bmp),
        ("ico", F::Ico),
        ("tiff", F::Tiff),
    ]
    .map(|(e, f)| (e, picture(f)))
    .into();
    all.push(("svg", SVG.into()));
    std::thread::scope(|s| {
        for (ending, whole) in &all {
            let p = d.path().join(format!("x.{ending}"));
            s.spawn(move || {
                fs::write(&p, whole).unwrap();
                assert!(thumbs::decode(&p, 256).is_some(), "{ending}");
                let mut x = 12345u32;
                let mut rnd = |n: usize| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    x as usize % n
                };
                for i in 0..400 {
                    let mut b = whole.clone();
                    if i % 4 == 0 {
                        b.truncate(rnd(whole.len()));
                    }
                    for _ in 0..=rnd(6) {
                        if !b.is_empty() {
                            let at = rnd(b.len());
                            b[at] = [0, 0xff, 0x7f, 0x80, rnd(256) as u8][rnd(5)];
                        }
                    }
                    fs::write(&p, b).unwrap();
                    look(&p);
                }
            });
        }
    });
}

#[test]
fn pictures_that_claim_to_be_enormous() {
    let d = tempfile::tempdir().unwrap();
    // A PNG of 100,000 by 100,000 pixels, in a few bytes.
    let mut b = picture(image::ImageFormat::Png);
    b[16..20].copy_from_slice(&100_000u32.to_be_bytes());
    b[20..24].copy_from_slice(&100_000u32.to_be_bytes());
    // The checksum of the header has to fit, or nobody would look further.
    let mut crc = !0u32;
    for x in &b[12..29] {
        crc ^= u32::from(*x);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { crc >> 1 ^ 0xedb8_8320 } else { crc >> 1 };
        }
    }
    b[29..33].copy_from_slice(&(!crc).to_be_bytes());
    let p = d.path().join("big.png");
    fs::write(&p, b).unwrap();
    let t = Instant::now();
    assert!(thumbs::decode(&p, 256).is_none());
    // A drawing of a million by a million.
    let p = d.path().join("big.svg");
    fs::write(&p, SVG.replace("width=\"64\"", "width=\"1e6\"").replace("height=\"64\"", "height=\"1e6\"")).unwrap();
    if let Some((w, h, _)) = thumbs::decode(&p, 256) {
        assert!(w <= 256 && h <= 256);
    }
    assert!(t.elapsed() < Duration::from_secs(20));
}

#[test]
fn drawings_that_never_end() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("x.svg");
    let g = |n: usize| {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\">{}{}</svg>",
            "<g opacity=\"0.5\">".repeat(n),
            "</g>".repeat(n)
        )
    };
    let mut laughs = String::from("<!DOCTYPE svg [<!ENTITY a \"aaaaaaaaaaaaaaaaaaaa\">");
    for (a, b) in ["ab", "bc", "cd", "de", "ef", "fg", "gh", "hi"].map(|s| s.split_at(1)) {
        laughs.push_str(&format!("<!ENTITY {b} \"{}\">", format!("&{a};").repeat(20)));
    }
    laughs.push_str("]><svg xmlns=\"http://www.w3.org/2000/svg\" width=\"9\" height=\"9\"><text>&i;</text></svg>");
    let itself = r##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="9" height="9"><g id="a"><use xlink:href="#a"/></g><pattern id="p" width="1" height="1"><rect width="9" height="9" fill="url(#p)"/></pattern><rect width="9" height="9" fill="url(#p)"/><image xlink:href="x.svg" width="9" height="9"/></svg>"##;
    for s in [g(500), g(3_000), g(100_000), laughs, itself.into()] {
        fs::write(&p, s).unwrap();
        // With no more room for recursion than the threads of the app have.
        let q = p.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        assert!(platter::core::sync::spawn("test", move || {
            look(&q);
            tx.send(()).unwrap();
        }));
        rx.recv_timeout(Duration::from_secs(20)).expect("ended");
    }
}

#[test]
fn texts_of_any_kind() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("x.txt");
    let long = "x".repeat(3_000_000);
    let marks = "a\u{300}".repeat(100_000);
    for b in [
        &b""[..],
        b"\0\0\0",
        b"\xff\xfe\xfd",
        b"\r\r\n\n\r",
        b"\x1b[31mred\x1b[0m\x07",
        long.as_bytes(),
        marks.as_bytes(),
        "\u{202e}abc\u{200b}".as_bytes(),
        b"last line without end",
    ] {
        fs::write(&p, b).unwrap();
        if let Some(t) = TextFile::open(&p) {
            t.scan(|| ());
            let n = t.state().rows;
            for at in [0, 1, n / 2, n, u64::from(u32::MAX), u64::MAX] {
                t.block(at);
            }
        }
    }
    // It becomes shorter while it is being read.
    fs::write(&p, "line\n".repeat(200_000)).unwrap();
    if let Some(t) = TextFile::open(&p) {
        t.scan(|| ());
        fs::write(&p, "short").unwrap();
        for at in 0..200 {
            t.block(at);
        }
    }
}

#[test]
fn documents_and_films() {
    let d = tempfile::tempdir().unwrap();
    for (n, b) in [
        ("a.pdf", &b"%PDF-1.7\nnothing"[..]),
        ("a.mp4", b"\0\0\0\x20ftypisom nonsense"),
        ("a.mp3", b"ID3\x04\0\0\x7f\x7f\x7f\x7f"),
        ("a.ttf", b"\0\x01\0\0\0\xff\0\0"),
        ("a.docx", b"PK\x03\x04 no"),
    ] {
        let p = d.path().join(n);
        fs::write(&p, b).unwrap();
        assert!(thumbs::large(&p).is_none(), "{n}");
        assert!(pages::sizes(&p).is_err(), "{n}");
        assert!(pages::draw(&p, 0, 100).is_none(), "{n}");
        assert!(pages::font(&p).is_none(), "{n}");
        assert!(media::probe(&p).is_none_or(|i| i.video.is_none()), "{n}");
        assert!(media::still(&p, 100).is_none(), "{n}");
    }
    custom_icon::list(d.path());
}
