//! New names for several files at once.

use super::kinds::extension;

/// How new names are made from the old ones.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rule {
    Replace,
    Add,
    Number,
}

/// Everything the dialog asks for. Only the fields of the chosen rule count.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub rule: Rule,
    pub find: String,
    pub with: String,
    pub before: String,
    pub after: String,
    pub base: String,
    pub start: String,
}

impl Default for Plan {
    fn default() -> Self {
        let e = String::new;
        Self { rule: Rule::Replace, find: e(), with: e(), before: e(), after: e(), base: e(), start: "1".into() }
    }
}

/// `("photo", ".jpg")`. Folders have no extension.
fn parts(name: &str, dir: bool) -> (&str, &str) {
    match extension(name.as_bytes()) {
        Some(e) if !dir => name.split_at(name.len() - e.len() - 1),
        _ => (name, ""),
    }
}

/// Replace every occurrence, upper or lower case.
fn replace(name: &str, find: &str, with: &str) -> String {
    if find.is_empty() {
        return name.into();
    }
    let find: Vec<char> = find.chars().flat_map(char::to_lowercase).collect();
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        // Some letters become two in lower case, so count what was used up.
        let (mut j, mut k) = (i, 0);
        while k < find.len() && j < chars.len() {
            let low: Vec<char> = chars[j].to_lowercase().collect();
            if !find[k..].starts_with(&low) {
                break;
            }
            k += low.len();
            j += 1;
        }
        if k == find.len() {
            out.push_str(with);
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

impl Plan {
    /// The new name of each file, given its old one and whether it is a folder.
    pub fn names(&self, old: &[(String, bool)]) -> Vec<String> {
        let first: u64 = self.start.trim().parse().unwrap_or(1);
        // "001" asks for three digits; otherwise as many as the last one needs.
        // More than twenty is no number any more, and no name could hold it.
        let asked = self.start.trim().len().min(20);
        let digits = asked.max(first.saturating_add(old.len().saturating_sub(1) as u64).to_string().len());
        old.iter()
            .enumerate()
            .map(|(i, (name, dir))| {
                let (stem, ext) = parts(name, *dir);
                match self.rule {
                    Rule::Replace => format!("{}{ext}", replace(stem, &self.find, &self.with)),
                    Rule::Add => format!("{}{stem}{}{ext}", self.before, self.after),
                    Rule::Number => {
                        let base = self.base.trim();
                        let gap = if base.is_empty() { "" } else { " " };
                        format!("{base}{gap}{:0digits$}{ext}", first.saturating_add(i as u64))
                    }
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_new_names() {
        let old: Vec<(String, bool)> =
            [("IMG_01.JPG", false), ("img_02.tar.gz", false), ("img.d", true), (".img", false)]
                .map(|(n, d)| (n.to_string(), d))
                .into();
        let p = |f: &dyn Fn(&mut Plan)| {
            let mut p = Plan::default();
            f(&mut p);
            p.names(&old)
        };
        assert_eq!(
            p(&|p| (p.find, p.with) = ("img".into(), "pic".into())),
            ["pic_01.JPG", "pic_02.tar.gz", "pic.d", ".pic"]
        );
        // Nothing to find: nothing changes. The ending is left alone.
        assert_eq!(p(&|_| {})[0], "IMG_01.JPG");
        assert_eq!(p(&|p| (p.find, p.with) = ("jpg".into(), "png".into()))[0], "IMG_01.JPG");
        assert_eq!(
            p(&|p| (p.rule, p.before, p.after) = (Rule::Add, "a ".into(), " b".into()))[0..3],
            ["a IMG_01 b.JPG", "a img_02.tar b.gz", "a img.d b"]
        );
        assert_eq!(
            p(&|p| (p.rule, p.base, p.start) = (Rule::Number, "Trip".into(), "8".into())),
            ["Trip 08.JPG", "Trip 09.gz", "Trip 10", "Trip 11"]
        );
        assert_eq!(p(&|p| (p.rule, p.start) = (Rule::Number, "001".into()))[1], "002.gz");
        assert_eq!(p(&|p| (p.rule, p.start) = (Rule::Number, "0".repeat(70_000)))[0].len(), 24);
        assert_eq!(p(&|p| (p.rule, p.start) = (Rule::Number, u64::MAX.to_string()))[1], format!("{}.gz", u64::MAX));
        assert_eq!(replace("İstanbul ß", "istanbul", "x"), "İstanbul ß");
    }
}
