//! What a file is, judged by its extension. Never opens the file, so it costs
//! nothing even for a folder with a hundred thousand entries.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::OnceLock;

/// A rough sort of file: enough to choose an icon and a program.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[repr(u8)]
pub enum Class {
    Folder,
    Image,
    Video,
    Audio,
    Pdf,
    Document,
    Sheet,
    Slides,
    Text,
    Code,
    Archive,
    DiskImage,
    Font,
    Model,
    Data,
    Program,
    Other,
}

/// The six groups the space analyser adds up. The order is fixed because each
/// one always has the same colour.
pub const GROUPS: [&str; 6] = [
    "Video and audio",
    "Pictures",
    "Archives and disk images",
    "Documents and code",
    "AI models and data",
    "Everything else",
];

impl Class {
    /// A place in the breakdown by type.
    pub fn group(self) -> usize {
        match self {
            Class::Video | Class::Audio => 0,
            Class::Image => 1,
            Class::Archive | Class::DiskImage => 2,
            Class::Pdf | Class::Document | Class::Sheet | Class::Slides | Class::Text | Class::Code | Class::Font => 3,
            Class::Model | Class::Data => 4,
            Class::Folder | Class::Program | Class::Other => 5,
        }
    }

    /// One of them, in a word.
    pub fn noun(self) -> &'static str {
        match self {
            Class::Folder => "Folder",
            Class::Image => "image",
            Class::Video => "video",
            Class::Audio => "audio",
            Class::Pdf => "document",
            Class::Document => "document",
            Class::Sheet => "spreadsheet",
            Class::Slides => "presentation",
            Class::Text => "text",
            Class::Code => "source",
            Class::Archive => "archive",
            Class::DiskImage => "disk image",
            Class::Font => "font",
            Class::Model => "model",
            Class::Data => "data",
            Class::Program => "program",
            Class::Other => "file",
        }
    }
}

/// Extensions fit in eight bytes, so a lookup is one integer hash.
#[derive(Default)]
struct IntHasher(u64);
impl Hasher for IntHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, _: &[u8]) {
        unreachable!("only u64 keys")
    }
    fn write_u64(&mut self, n: u64) {
        let h = n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = h ^ (h >> 32);
    }
}

type Table = HashMap<u64, Class, BuildHasherDefault<IntHasher>>;

fn key(ext: &[u8]) -> Option<u64> {
    if ext.is_empty() || ext.len() > 8 {
        return None;
    }
    let mut k = 0u64;
    for &b in ext {
        k = (k << 8) | b.to_ascii_lowercase() as u64;
    }
    Some(k)
}

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        let groups: &[(Class, &str)] = &[
            (Class::Image, "png jpg jpeg jpe jfif gif webp bmp ico tif tiff svg svgz heic heif avif jxl raw cr2 cr3 nef arw dng orf rw2 psd xcf kra exr hdr tga ppm pgm"),
            (Class::Video, "mp4 m4v mkv webm avi mov wmv flv mpg mpeg m2ts mts vob 3gp ogv rmvb"),
            (Class::Audio, "mp3 flac wav ogg oga opus m4a aac wma aiff aif ape mid midi mka"),
            (Class::Pdf, "pdf"),
            (Class::Document, "doc docx odt rtf epub mobi azw3 pages djvu ps tex"),
            (Class::Sheet, "xls xlsx xlsm ods csv tsv numbers"),
            (Class::Slides, "ppt pptx odp key"),
            (Class::Text, "txt md markdown log rst org nfo srt vtt ass conf cfg ini env"),
            (Class::Code, "rs c h cc cpp cxx hpp hxx py pyi ipynb js mjs cjs jsx ts tsx java kt kts go rb php swift m mm cs lua pl sh bash zsh fish ps1 bat html htm css scss sass less xml json jsonc yaml yml toml sql vue svelte dart zig asm s cmake gradle mk nix diff patch arxml dts proto"),
            (Class::Archive, "zip tar gz tgz bz2 tbz xz txz zst tzst lz lz4 lzma 7z rar cab ar cpio deb rpm apk jar war whl"),
            (Class::DiskImage, "iso img vhd vhdx vmdk vdi qcow2 qcow dmg wim esd squashfs ova"),
            (Class::Font, "ttf otf woff woff2 ttc pfb"),
            (Class::Model, "gguf ggml safetens ckpt pt pth onnx tflite h5 keras mlmodel"),
            (Class::Data, "bin dat db sqlite sqlite3 parquet arrow feather npy npz pkl pickle pak rdb mdb hdf5"),
            (Class::Program, "exe msi dll so o a ko class pyc appimage snap flatpak elf run desktop"),
        ];
        let mut t = Table::default();
        for (class, list) in groups {
            for ext in list.split(' ') {
                t.insert(key(ext.as_bytes()).expect("extension fits"), *class);
            }
        }
        t
    })
}

/// What follows the last dot, if that is an ending.
pub fn extension(name: &[u8]) -> Option<&[u8]> {
    let dot = memchr::memrchr(b'.', name)?;
    // A leading dot marks a hidden file, not an extension.
    (dot > 0 && dot + 1 < name.len()).then(|| &name[dot + 1..])
}

/// The class that goes with this name.
pub fn classify(name: &[u8]) -> Class {
    let Some(ext) = extension(name) else {
        return Class::Other;
    };
    if ext.eq_ignore_ascii_case(b"safetensors") {
        return Class::Model;
    }
    key(ext).and_then(|k| table().get(&k).copied()).unwrap_or(Class::Other)
}

fn usual_name(ext: &[u8]) -> Option<&'static str> {
    const NAMES: [(&str, &str); 26] = [
        ("txt", "Text"),
        ("md", "Markdown"),
        ("doc", "Word document"),
        ("docx", "Word document"),
        ("odt", "Text document"),
        ("xls", "Excel spreadsheet"),
        ("xlsx", "Excel spreadsheet"),
        ("ods", "Spreadsheet"),
        ("ppt", "PowerPoint slides"),
        ("pptx", "PowerPoint slides"),
        ("odp", "Presentation"),
        ("csv", "CSV table"),
        ("html", "Web page"),
        ("htm", "Web page"),
        ("py", "Python script"),
        ("sh", "Shell script"),
        ("rs", "Rust source"),
        ("js", "JavaScript"),
        ("ts", "TypeScript"),
        ("log", "Log"),
        ("json", "JSON"),
        ("deb", "Debian package"),
        ("rpm", "RPM package"),
        ("appimage", "AppImage program"),
        ("desktop", "Launcher"),
        ("iso", "Disc image"),
    ];
    NAMES.iter().find(|(n, _)| n.as_bytes().eq_ignore_ascii_case(ext)).map(|(_, l)| *l)
}

/// "PNG image", "Word document", "Folder", "File".
pub fn describe(name: &str, class: Class) -> String {
    if class == Class::Folder {
        return "Folder".into();
    }
    match extension(name.as_bytes()) {
        // The names people use, where there is one.
        Some(e) if let Some(known) = usual_name(e) => known.into(),
        Some(e) if e.len() <= 12 && e.is_ascii() => {
            let e = String::from_utf8_lossy(e).to_uppercase();
            format!("{e} {}", class.noun())
        }
        _ => "File".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes() {
        assert_eq!(classify(b"photo.JPG"), Class::Image);
        assert_eq!(classify(b"a.tar.gz"), Class::Archive);
        assert_eq!(classify(b"model.safetensors"), Class::Model);
        assert_eq!(classify(b".bashrc"), Class::Other);
        assert_eq!(classify(b"noext"), Class::Other);
        assert_eq!(classify(b"trailing."), Class::Other);
        assert_eq!(classify(b"x.averyverylongextension"), Class::Other);
    }

    #[test]
    fn descriptions() {
        assert_eq!(describe("a.png", Class::Image), "PNG image");
        assert_eq!(describe("Makefile", Class::Other), "File");
        assert_eq!(describe("Report.DOCX", Class::Document), "Word document");
    }
}
