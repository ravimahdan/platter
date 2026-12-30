//! All of a text file, however long it is.
//!
//! The file is never loaded as a whole. A thread runs through it once and notes
//! where every 64th row starts; to show a page, only that part is read. A row
//! is a line, except that a very long line is cut into several.

use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use super::sync::lock;

/// Rows between two notes.
pub const EVERY: u64 = 64;
/// The longest row, in bytes. Files without line breaks do exist.
const LONG: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark {
    at: u64,
    /// Line breaks before it.
    line: u64,
    /// At the start of a line, not in the middle of a long one.
    fresh: bool,
}

#[derive(Default)]
struct Index {
    marks: Vec<Mark>,
    rows: u64,
    lines: u64,
    seen: u64,
    done: bool,
}

enum Source {
    File(File),
    Memory(Vec<u8>),
}

/// A text that is read bit by bit. Only the places of its lines are kept.
pub struct TextFile {
    from: Source,
    pub len: u64,
    index: Mutex<Index>,
    pub stop: AtomicBool,
}

/// Part of a line, short enough to be drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub text: String,
    /// The number of the line, if one starts here.
    pub line: Option<u64>,
}

/// How far the reading has come.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub rows: u64,
    pub lines: u64,
    pub seen: u64,
    pub done: bool,
}

/// One row at the start of `b`: how much of it to show, how far to go on, and
/// whether a line ended. `None` if more of the file is needed to say.
fn step(b: &[u8], last: bool) -> Option<(usize, usize, bool)> {
    let part = &b[..b.len().min(LONG)];
    match memchr::memchr(b'\n', part) {
        Some(n) => Some((n, n + 1, true)),
        None if b.len() >= LONG => Some((LONG, LONG, false)),
        None if last && !b.is_empty() => Some((b.len(), b.len(), false)),
        None => None,
    }
}

fn is_text(start: &[u8]) -> bool {
    if start.contains(&0) {
        return false;
    }
    let odd = start.iter().filter(|&&b| b < 32 && !matches!(b, b'\n' | b'\r' | b'\t' | 0x0c | 0x1b | 0x08)).count();
    odd * 20 <= start.len()
}

fn wide(b: &[u8]) -> Option<Vec<u8>> {
    let big = match b {
        [0xff, 0xfe, ..] => false,
        [0xfe, 0xff, ..] => true,
        _ => return None,
    };
    let units = b[2..]
        .chunks_exact(2)
        .map(|p| if big { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) });
    Some(char::decode_utf16(units).map(|c| c.unwrap_or('\u{fffd}')).collect::<String>().into_bytes())
}

impl TextFile {
    /// `None` if it is not text, or not a plain file.
    pub fn open(path: &Path) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        if !meta.is_file() {
            return None; // Reading a pipe would wait for ever.
        }
        let f = File::open(path).ok()?;
        let mut start = vec![0; 8192.min(meta.len() as usize)];
        f.read_exact_at(&mut start, 0).ok()?;
        let new = |from, len| Some(Self { from, len, index: Default::default(), stop: false.into() });
        if matches!(start[..], [0xff, 0xfe, ..] | [0xfe, 0xff, ..]) && meta.len() < 64_000_000 {
            let mut all = vec![0; meta.len() as usize];
            f.read_exact_at(&mut all, 0).ok()?;
            let all = wide(&all)?;
            let len = all.len() as u64;
            return new(Source::Memory(all), len);
        }
        is_text(&start).then_some(())?;
        new(Source::File(f), meta.len())
    }

    fn read(&self, at: u64, max: usize) -> io::Result<Vec<u8>> {
        let n = (self.len.saturating_sub(at) as usize).min(max);
        match &self.from {
            Source::Memory(m) => Ok(m[at as usize..at as usize + n].to_vec()),
            Source::File(f) => {
                let mut b = vec![0; n];
                let mut have = 0;
                while have < n {
                    match f.read_at(&mut b[have..], at + have as u64)? {
                        0 => break, // It has become shorter meanwhile.
                        k => have += k,
                    }
                }
                b.truncate(have);
                Ok(b)
            }
        }
    }

    /// Run through the file. `tell` is called when there is more to show.
    pub fn scan(&self, tell: impl Fn()) {
        const PIECE: usize = 4 << 20;
        let mut at = Mark { at: 0, line: 0, fresh: true };
        let (mut rows, mut piece) = (0u64, 64 << 10);
        loop {
            let b = self.read(at.at, piece).unwrap_or_default();
            let last = at.at + b.len() as u64 >= self.len || b.is_empty();
            let mut marks = Vec::new();
            let mut p = 0;
            while let Some((_, next, ended)) = step(&b[p..], last) {
                if rows.is_multiple_of(EVERY) {
                    marks.push(at);
                }
                rows += 1;
                p += next;
                at = Mark { at: at.at + next as u64, line: at.line + u64::from(ended), fresh: ended };
            }
            let mut i = lock(&self.index);
            i.marks.append(&mut marks);
            (i.rows, i.seen, i.done) = (rows, at.at, last);
            i.lines = at.line + u64::from(!at.fresh);
            drop(i);
            tell();
            if last || self.stop.load(Relaxed) {
                return;
            }
            piece = PIECE;
        }
    }

    /// How much has been read.
    pub fn state(&self) -> State {
        let i = lock(&self.index);
        State { rows: i.rows, lines: i.lines, seen: i.seen, done: i.done }
    }

    /// The rows of one block: row `n * EVERY` and those after it.
    pub fn block(&self, n: u64) -> Vec<Row> {
        let Some(mut at) = lock(&self.index).marks.get(n as usize).copied() else { return Vec::new() };
        // Four more bytes, for a character that sits on the edge.
        let b = self.read(at.at, EVERY as usize * LONG + 4).unwrap_or_default();
        let last = at.at + b.len() as u64 >= self.len;
        let mut out = Vec::new();
        let mut p = 0;
        while out.len() < EVERY as usize
            && let Some((show, next, ended)) = step(&b[p..], last)
        {
            let cont = |i: usize| b.get(i).is_some_and(|c| c & 0xc0 == 0x80);
            let (mut from, mut to) = (p, p + show);
            // A character cut in two belongs to the row it starts in.
            if !at.fresh {
                from += (0..3).take_while(|&k| cont(from + k)).count();
            }
            if !ended {
                to += (0..3).take_while(|&k| cont(to + k)).count();
            }
            out.push(Row { text: clean(&b[from.min(to)..to]), line: at.fresh.then_some(at.line + 1) });
            p += next;
            at = Mark { at: at.at + next as u64, line: at.line + u64::from(ended), fresh: ended };
        }
        out
    }
}

/// Text ready to be shown: without the colours a terminal would use, and
/// without anything else that cannot be seen.
fn clean(b: &[u8]) -> String {
    let s: std::borrow::Cow<str> = match std::str::from_utf8(b) {
        Ok(s) => s.into(),
        // Old files from Western Europe.
        Err(_) => b.iter().map(|&c| c as char).collect::<String>().into(),
    };
    let mut out = String::with_capacity(s.len());
    let mut it = s.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\t' => out.push_str("    "),
            '\u{1b}' => {
                if it.next_if_eq(&'[').is_some() {
                    while it.next_if(|c| !c.is_ascii_alphabetic()).is_some() {}
                    it.next();
                }
            }
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(b: &[u8]) -> (tempfile::TempDir, Option<TextFile>) {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.txt");
        std::fs::write(&p, b).unwrap();
        let t = TextFile::open(&p);
        if let Some(t) = &t {
            t.scan(|| ());
        }
        (d, t)
    }

    fn all(t: &TextFile) -> Vec<Row> {
        (0..t.state().rows.div_ceil(EVERY)).flat_map(|n| t.block(n)).collect()
    }

    #[test]
    fn every_line_is_there() {
        let want: Vec<String> = (0..200_000).map(|i| format!("line {i} é")).collect();
        let (_d, t) = file(want.join("\n").as_bytes());
        let t = t.unwrap();
        let s = t.state();
        assert_eq!((s.rows, s.lines, s.done, s.seen), (200_000, 200_000, true, t.len));
        let rows = all(&t);
        assert!(rows.iter().map(|r| &r.text).eq(want.iter()));
        assert_eq!(rows[4711].line, Some(4712));
    }

    #[test]
    fn long_lines_are_cut_between_characters() {
        let long = "aé€".repeat(20_000);
        let (_d, t) = file(format!("one\n{long}\n\nlast\n").as_bytes());
        let t = t.unwrap();
        let rows = all(&t);
        assert_eq!(t.state().lines, 4);
        assert_eq!(rows.len() as u64, t.state().rows);
        assert_eq!(rows[1..rows.len() - 2].iter().map(|r| r.text.as_str()).collect::<String>(), long);
        assert_eq!(rows.iter().filter_map(|r| r.line).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!(rows.last().unwrap().text, "last");
    }

    #[test]
    fn other_kinds_of_text() {
        assert!(file(b"\x7fELF\0\0").1.is_none());
        assert_eq!(file(b"").1.unwrap().state().rows, 0);
        let row = |b: &[u8]| all(&file(b).1.unwrap())[0].text.clone();
        assert_eq!(row(b"\xff\xfeH\0i\0\n\0"), "Hi");
        assert_eq!(row(b"caf\xe9"), "café");
        assert_eq!(row(b"\x1b[31mred\x1b[0m\tx\r\n"), "red    x");
        // A line break right at the limit.
        let (_d, t) = file(&[vec![b'x'; LONG], b"\nend".to_vec()].concat());
        assert_eq!(all(&t.unwrap()).last().unwrap().text, "end");
    }
}
