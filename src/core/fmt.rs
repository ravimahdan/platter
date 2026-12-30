//! Turning numbers into text.

/// Decimal units, the same ones printed on a drive's box (1 TB = 1000 GB).
pub fn bytes(n: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    if n < 1000 {
        return format!("{n} B");
    }
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    // Rounding can carry 999.95 up to "1000"; step to the next unit instead.
    if v >= 999.5 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    if v < 10.0 {
        format!("{v:.2} {}", UNITS[u])
    } else if v < 100.0 {
        format!("{v:.1} {}", UNITS[u])
    } else {
        format!("{v:.0} {}", UNITS[u])
    }
}

/// 1234567 -> "1,234,567"
pub fn count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `1 item`, `2 items`, with thousands separated.
pub fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", count(n), if n == 1 { one } else { many })
}

/// The last part of a path, as it is shown.
pub fn name(p: &std::path::Path) -> String {
    p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned()
}

/// Seconds since 1970.
pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// A moment on the clock and calendar here.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Local {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub yday: i32,
}

/// Seconds since 1970, in the local time zone.
pub fn local(t: i64) -> Local {
    // SAFETY: localtime_r writes only into the struct we pass it.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        let t = t as libc::time_t;
        libc::localtime_r(&t, &mut tm);
        tm
    };
    Local {
        year: tm.tm_year + 1900,
        month: (tm.tm_mon + 1) as u32,
        day: tm.tm_mday as u32,
        hour: tm.tm_hour as u32,
        minute: tm.tm_min as u32,
        second: tm.tm_sec as u32,
        yday: tm.tm_yday,
    }
}

/// "Today, 14:05" or "3 Dec 2026, 18:40", or whatever else the user prefers.
pub fn date(t: i64, now: i64) -> String {
    if t == 0 {
        return "—".into();
    }
    super::dates::used().text(t, &super::dates::Days::new(now))
}

/// ISO form without a zone, as the trash specification wants it.
pub fn iso(t: i64) -> String {
    let d = local(t);
    format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", d.year, d.month, d.day, d.hour, d.minute, d.second)
}

/// `5 s`, `2 min`: rounded, as it is only a guess.
pub fn duration(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    match s {
        0..=59 => format!("{s} s"),
        60..=3599 => format!("{} min {} s", s / 60, s % 60),
        _ => format!("{} h {} min", s / 3600, s % 3600 / 60),
    }
}

/// `rwxr-x---`, as `ls` writes it.
pub fn permissions(mode: u32) -> String {
    let mut s = String::with_capacity(9);
    for (i, c) in "rwxrwxrwx".chars().enumerate() {
        s.push(if mode & (0o400 >> i) != 0 { c } else { '-' });
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(999), "999 B");
        assert_eq!(bytes(1000), "1.00 KB");
        assert_eq!(bytes(999_999), "1.00 MB");
        assert_eq!(bytes(2_000_398_934_016), "2.00 TB");
        assert_eq!(bytes(212_900_000_000), "213 GB");
        assert_eq!(bytes(u64::MAX), "18447 PB");
    }

    #[test]
    fn counts_and_modes() {
        assert_eq!(count(7), "7");
        assert_eq!(count(1234567), "1,234,567");
        assert_eq!(plural(1, "item", "items"), "1 item");
        assert_eq!(permissions(0o754), "rwxr-xr--");
    }

    #[test]
    fn dates() {
        let now = now();
        assert!(date(now, now).starts_with("Today, "));
        assert!(date(now - 86_400 * 400, now).contains(','));
        assert_eq!(date(0, now), "—");
    }
}
