//! The kinds of file that can be made from the "New" menu: a few everyday ones,
//! and whatever the user has put into their Templates folder.

use std::io;
use std::path::{Path, PathBuf};

use super::{kinds, places};

/// Where a kind of file stands in the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Office,
    Text,
    Code,
    Templates,
}

#[derive(Clone, Debug, PartialEq)]
enum Contents {
    Ready(&'static [u8]),
    File(PathBuf),
}

/// A kind of file that can be made.
#[derive(Clone, Debug, PartialEq)]
pub struct NewFile {
    pub label: String,
    /// The name it starts with, which can be changed right away.
    pub name: String,
    pub group: Group,
    /// May be run as a program.
    pub program: bool,
    contents: Contents,
}

impl NewFile {
    /// What is in a new one.
    pub fn read(&self) -> io::Result<Vec<u8>> {
        match &self.contents {
            Contents::Ready(b) => Ok(b.to_vec()),
            Contents::File(p) => std::fs::read(p),
        }
    }
}

const HTML: &[u8] = b"<!DOCTYPE html>
<html lang=\"en\">
<head>
  <meta charset=\"utf-8\">
  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">
  <title>Page</title>
</head>
<body>

</body>
</html>
";

/// The user's folder of templates, if the desktop has one.
pub fn templates_dir() -> Option<PathBuf> {
    places::user_dir("XDG_TEMPLATES_DIR", "Templates").filter(|p| p.is_dir())
}

/// Everything on offer, in the order of the menu.
pub fn all() -> Vec<NewFile> {
    use Group::*;
    let ready = |group, label: &str, name: &str, program, b: &'static [u8]| NewFile {
        label: label.into(),
        name: name.into(),
        group,
        program,
        contents: Contents::Ready(b),
    };
    let mut v = vec![
        ready(Text, "Text file", "New file.txt", false, b""),
        ready(Text, "Markdown", "New file.md", false, b""),
        ready(Text, "Empty file", "New file", false, b""),
        ready(Office, "Word document", "New document.docx", false, include_bytes!("../../assets/blank/blank.docx")),
        ready(Office, "Spreadsheet", "New spreadsheet.xlsx", false, include_bytes!("../../assets/blank/blank.xlsx")),
        ready(Office, "Presentation", "New presentation.pptx", false, include_bytes!("../../assets/blank/blank.pptx")),
        ready(Code, "Python script", "new_script.py", true, b"#!/usr/bin/env python3\n\n"),
        ready(Code, "Shell script", "new_script.sh", true, b"#!/usr/bin/env bash\nset -eu\n\n"),
        ready(Code, "Web page", "index.html", false, HTML),
        ready(Code, "JSON", "New file.json", false, b"{\n}\n"),
        ready(Code, "CSV table", "New table.csv", false, b""),
    ];
    if let Some(d) = templates_dir() {
        v.extend(from_folder(&d));
    }
    v
}

fn from_folder(dir: &Path) -> Vec<NewFile> {
    use std::os::unix::fs::PermissionsExt;
    let mut v: Vec<NewFile> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok().filter(|n| !n.starts_with('.') && !n.ends_with('~'))?;
            let m = std::fs::metadata(e.path()).ok().filter(|m| m.is_file() && m.len() < 200_000_000)?;
            let label = match kinds::extension(name.as_bytes()) {
                Some(x) => name[..name.len() - x.len() - 1].to_string(),
                None => name.clone(),
            };
            Some(NewFile {
                label,
                name,
                group: Group::Templates,
                program: m.permissions().mode() & 0o100 != 0,
                contents: Contents::File(e.path()),
            })
        })
        .collect();
    v.sort_by(|a, b| super::listing::natural(&a.name, &b.name));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_office_files_are_whole_and_name_nobody() {
        for f in all().iter().filter(|f| f.group == Group::Office) {
            let b = f.read().unwrap();
            assert!(b.starts_with(b"PK\x03\x04"), "{}", f.name);
            // Where Office keeps the author's name.
            assert!(memchr::memmem::find(&b, b"docProps").is_none(), "{}", f.name);
        }
    }

    #[test]
    fn templates_are_offered_by_name() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("Letter.odt"), "dear").unwrap();
        std::fs::write(d.path().join(".hidden"), "").unwrap();
        std::fs::create_dir(d.path().join("folder")).unwrap();
        let v = from_folder(d.path());
        assert_eq!(v.len(), 1);
        assert_eq!(
            (v[0].label.as_str(), v[0].name.as_str(), v[0].read().unwrap()),
            ("Letter", "Letter.odt", b"dear".to_vec())
        );
    }
}
