//! How dates are written. The user picks a style; the clock and the order of
//! day and month follow the desktop unless told otherwise.
//!
//! A date is made of parts, so that a list can put each part into a small
//! column of its own: days below days, times below times.

use std::borrow::Cow;
use std::sync::{PoisonError, RwLock};

use super::fmt::{Local, local};

/// The order and length of a date.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Style {
    /// "Today", "Yesterday", then 29 Dec 2026.
    Near,
    /// 29 Dec 2026
    Short,
    /// 29 December 2026
    Long,
    /// 29/12/2026
    Numbers,
    /// 2026-12-29
    Iso,
}

/// Twelve or twenty-four hours.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Clock {
    Desktop,
    H12,
    H24,
}

/// What the user chose.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Dates {
    pub style: Style,
    pub weekday: bool,
    pub seconds: bool,
    pub clock: Clock,
}

impl Default for Dates {
    fn default() -> Self {
        Self { style: Style::Near, weekday: false, seconds: false, clock: Clock::Desktop }
    }
}

impl Style {
    /// All of them, in the order they are offered.
    pub const ALL: [Style; 5] = [Self::Near, Self::Short, Self::Long, Self::Numbers, Self::Iso];

    fn id(self) -> &'static str {
        match self {
            Self::Near => "near",
            Self::Short => "short",
            Self::Long => "long",
            Self::Numbers => "numbers",
            Self::Iso => "iso",
        }
    }
}

impl Dates {
    /// For the settings file: `short weekday seconds 24h`.
    pub fn text(&self) -> String {
        let mut s = self.style.id().to_string();
        for (on, word) in [
            (self.weekday, " weekday"),
            (self.seconds, " seconds"),
            (self.clock == Clock::H12, " 12h"),
            (self.clock == Clock::H24, " 24h"),
        ] {
            if on {
                s.push_str(word);
            }
        }
        s
    }

    /// What the settings file says, or the usual style.
    pub fn parse(s: &str) -> Self {
        let mut d = Self::default();
        for w in s.split_whitespace() {
            match w {
                "weekday" => d.weekday = true,
                "seconds" => d.seconds = true,
                "12h" => d.clock = Clock::H12,
                "24h" => d.clock = Clock::H24,
                _ => d.style = Style::ALL.into_iter().find(|k| k.id() == w).unwrap_or(d.style),
            }
        }
        d
    }

    /// The same, with nothing left open.
    pub fn form(&self, desktop_24h: Option<bool>) -> Form {
        let (half, month_first) = *locale();
        let half = match self.clock {
            Clock::Desktop => desktop_24h.map_or(half, |h| !h),
            c => c == Clock::H12,
        };
        Form { style: self.style, weekday: self.weekday, seconds: self.seconds, time: true, half, month_first }
    }
}

/// Does the user's language count hours to 12, and name the month first?
fn locale() -> &'static (bool, bool) {
    static IT: std::sync::OnceLock<(bool, bool)> = std::sync::OnceLock::new();
    IT.get_or_init(|| {
        // SAFETY: the strings belong to the locale and are copied before it is
        // given back.
        unsafe {
            let l = libc::newlocale(libc::LC_TIME_MASK, c"".as_ptr(), std::ptr::null_mut());
            if l.is_null() {
                return (false, false);
            }
            let ask = |k| std::ffi::CStr::from_ptr(libc::nl_langinfo_l(k, l)).to_string_lossy().into_owned();
            let (time, day) = (ask(libc::T_FMT), ask(libc::D_FMT));
            libc::freelocale(l);
            (twelve(&time), month_leads(&day))
        }
    })
}

fn twelve(f: &str) -> bool {
    ["%I", "%l", "%r", "%p"].iter().any(|k| f.contains(k))
}

fn month_leads(f: &str) -> bool {
    let at = |k: [&str; 3]| k.iter().filter_map(|k| f.find(k)).min();
    f.contains("%D")
        || matches!((at(["%m", "%b", "%B"]), at(["%d", "%e", "%-d"])), (Some(m), Some(d)) if m < d && !f.starts_with("%Y") && !f.starts_with("%y"))
}

/// All that was chosen about dates.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Form {
    pub style: Style,
    pub weekday: bool,
    pub seconds: bool,
    pub time: bool,
    pub half: bool,
    pub month_first: bool,
}

impl std::hash::Hash for Style {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        (*self as u8).hash(h);
    }
}

/// One of the small columns.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    Weekday,
    Day,
    Month,
    Year,
    /// The whole date in numbers.
    Date,
    Time,
    Half,
    /// "Today", across everything before the time.
    Word,
}

impl Slot {
    /// Numbers of different length line up at their end.
    pub fn right(self) -> bool {
        matches!(self, Self::Day | Self::Time)
    }
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

/// 0 is a Sunday.
fn weekday(y: i32, m: u32, d: u32) -> usize {
    let y = if m < 3 { y - 1 } else { y };
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    (y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + T[(m as usize - 1).min(11)] + d as i32).rem_euclid(7)
        as usize
}

/// Which days are today and yesterday. Worked out once for a whole list.
#[derive(Clone, Copy)]
pub struct Days {
    today: (i32, i32),
    yesterday: (i32, i32),
}

impl Days {
    /// Today and yesterday, seen from now.
    pub fn new(now: i64) -> Self {
        let n = local(now);
        // Not a day of 24 hours earlier: some days have 23 or 25.
        let y = local(now - i64::from(n.hour * 3600 + n.minute * 60 + n.second) - 3600);
        Self { today: (n.year, n.yday), yesterday: (y.year, y.yday) }
    }
}

type Piece = (Slot, Cow<'static, str>);

impl Form {
    fn short(self, s: &'static str) -> &'static str {
        if self.style == Style::Long { s } else { &s[..3] }
    }

    /// The small columns from left to right, each with the texts that could be
    /// the widest one in it.
    pub fn slots(self) -> Vec<(Slot, Vec<&'static str>)> {
        let mut v = Vec::new();
        if self.weekday {
            v.push((Slot::Weekday, WEEKDAYS.map(|w| self.short(w)).to_vec()));
        }
        if matches!(self.style, Style::Numbers | Style::Iso) {
            v.push((Slot::Date, vec![if self.style == Style::Iso { "0000-00-00" } else { "00/00/0000" }]));
        } else {
            let month = (Slot::Month, MONTHS.map(|m| self.short(m)).to_vec());
            if self.month_first {
                v.extend([month, (Slot::Day, vec!["00,"])]);
            } else {
                v.extend([(Slot::Day, vec!["00"]), month]);
            }
            v.push((Slot::Year, vec!["0000"]));
        }
        if self.time {
            v.push((Slot::Time, vec![if self.seconds { "00:00:00" } else { "00:00" }]));
            if self.half {
                v.push((Slot::Half, vec!["AM", "PM"]));
            }
        }
        v
    }

    /// The longest word that can stand in place of a date.
    pub fn word(self) -> Option<&'static str> {
        (self.style == Style::Near).then_some("Yesterday")
    }

    /// Says a little less, for a column that is too narrow.
    pub fn shorter(self) -> Option<Self> {
        Some(match self {
            Self { style: Style::Long, .. } => Self { style: Style::Short, ..self },
            Self { weekday: true, .. } => Self { weekday: false, ..self },
            Self { seconds: true, .. } => Self { seconds: false, ..self },
            Self { time: true, .. } => Self { time: false, ..self },
            _ => return None,
        })
    }

    /// A date in its parts, each of which is drawn in a column of its own.
    pub fn pieces(self, t: i64, days: &Days) -> Vec<Piece> {
        self.of(&local(t), days)
    }

    fn of(self, d: &Local, days: &Days) -> Vec<Piece> {
        let mut v: Vec<Piece> = Vec::with_capacity(6);
        let near = |is: (i32, i32)| self.style == Style::Near && is == (d.year, d.yday);
        if near(days.today) {
            v.push((Slot::Word, "Today".into()));
        } else if near(days.yesterday) {
            v.push((Slot::Word, "Yesterday".into()));
        } else {
            if self.weekday {
                v.push((Slot::Weekday, self.short(WEEKDAYS[weekday(d.year, d.month, d.day)]).into()));
            }
            let month = self.short(MONTHS[(d.month as usize - 1).min(11)]);
            match (self.style, self.month_first) {
                (Style::Iso, _) => v.push((Slot::Date, format!("{:04}-{:02}-{:02}", d.year, d.month, d.day).into())),
                (Style::Numbers, false) => {
                    v.push((Slot::Date, format!("{:02}/{:02}/{}", d.day, d.month, d.year).into()))
                }
                (Style::Numbers, true) => {
                    v.push((Slot::Date, format!("{:02}/{:02}/{}", d.month, d.day, d.year).into()))
                }
                (_, false) => v.extend([
                    (Slot::Day, d.day.to_string().into()),
                    (Slot::Month, month.into()),
                    (Slot::Year, d.year.to_string().into()),
                ]),
                (_, true) => v.extend([
                    (Slot::Month, month.into()),
                    (Slot::Day, format!("{},", d.day).into()),
                    (Slot::Year, d.year.to_string().into()),
                ]),
            }
        }
        if self.time {
            let hour = if self.half { (d.hour + 11) % 12 + 1 } else { d.hour };
            let mut s =
                if self.half { format!("{hour}:{:02}", d.minute) } else { format!("{hour:02}:{:02}", d.minute) };
            if self.seconds {
                s.push_str(&format!(":{:02}", d.second));
            }
            v.push((Slot::Time, s.into()));
            if self.half {
                v.push((Slot::Half, if d.hour < 12 { "AM" } else { "PM" }.into()));
            }
        }
        v
    }

    /// In one piece: "Today, 2:05 PM" or "Tue 29 Dec 2026, 23:27".
    pub fn text(self, t: i64, days: &Days) -> String {
        join(&self.pieces(t, days))
    }
}

fn join(v: &[Piece]) -> String {
    let mut s = String::new();
    for (slot, text) in v {
        if !s.is_empty() {
            s.push_str(if *slot == Slot::Time { ", " } else { " " });
        }
        s.push_str(text);
    }
    s
}

/// Year, month and day of the day this many days after 1 January 1970.
pub fn civil(days: i64) -> (i64, i64, i64) {
    // Counted from 1 March of the year 0, so that a leap day comes last.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day = z.rem_euclid(146_097);
    let y = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let of_year = day - (365 * y + y / 4 - y / 100);
    let m = (5 * of_year + 2) / 153;
    let month = if m < 10 { m + 3 } else { m - 9 };
    (y + era * 400 + i64::from(month <= 2), month, of_year - (153 * m + 2) / 5 + 1)
}

static NOW_USED: RwLock<Form> = RwLock::new(Form {
    style: Style::Near,
    weekday: false,
    seconds: false,
    time: true,
    half: false,
    month_first: false,
});

/// Every date in the app is written like this from now on.
pub fn using(f: Form) {
    *NOW_USED.write().unwrap_or_else(PoisonError::into_inner) = f;
}

/// The style in use.
pub fn used() -> Form {
    *NOW_USED.read().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: Local = Local { year: 2026, month: 12, day: 3, hour: 23, minute: 7, second: 9, yday: 336 };
    const LATER: Days = Days { today: (2026, 363), yesterday: (2026, 362) };

    fn form(style: Style) -> Form {
        Form { style, weekday: false, seconds: false, time: true, half: true, month_first: false }
    }

    #[test]
    fn every_style() {
        let say = |f: Form| join(&f.of(&AT, &LATER));
        assert_eq!(
            Style::ALL.map(|s| say(form(s))),
            [
                "3 Dec 2026, 11:07 PM",
                "3 Dec 2026, 11:07 PM",
                "3 December 2026, 11:07 PM",
                "03/12/2026, 11:07 PM",
                "2026-12-03, 11:07 PM"
            ]
        );
        let all = Form { weekday: true, seconds: true, half: false, ..form(Style::Long) };
        assert_eq!(say(all), "Thursday 3 December 2026, 23:07:09");
        assert_eq!(say(Form { month_first: true, style: Style::Short, ..all }), "Thu Dec 3, 2026, 23:07:09");
        assert_eq!(say(Form { month_first: true, ..form(Style::Numbers) }), "12/03/2026, 11:07 PM");
    }

    #[test]
    fn today_and_yesterday() {
        let f = form(Style::Near);
        let on = |today, yesterday| join(&f.of(&AT, &Days { today, yesterday }));
        assert_eq!(on((2026, 336), (2026, 335)), "Today, 11:07 PM");
        assert_eq!(on((2026, 337), (2026, 336)), "Yesterday, 11:07 PM");
        assert_eq!(
            join(&form(Style::Short).of(&AT, &Days { today: (2026, 336), yesterday: (2026, 335) })),
            "3 Dec 2026, 11:07 PM"
        );
        let now = super::super::fmt::now();
        assert!(f.text(now, &Days::new(now)).starts_with("Today, "));
    }

    #[test]
    fn hours() {
        let say = |hour, half| {
            join(&Form { half, ..form(Style::Iso) }.of(&Local { hour, ..AT }, &LATER))
                .split_once(", ")
                .unwrap()
                .1
                .to_string()
        };
        assert_eq!([0, 9, 12, 13].map(|h| say(h, true)), ["12:07 AM", "9:07 AM", "12:07 PM", "1:07 PM"]);
        assert_eq!([0, 9, 12, 13].map(|h| say(h, false)), ["00:07", "09:07", "12:07", "13:07"]);
    }

    #[test]
    fn days_of_the_week() {
        assert_eq!(
            [(2026, 12, 30), (2024, 2, 29), (1970, 1, 1), (2000, 1, 1)].map(|(y, m, d)| WEEKDAYS[weekday(y, m, d)]),
            ["Wednesday", "Thursday", "Thursday", "Saturday"]
        );
    }

    #[test]
    fn every_part_has_a_place() {
        for style in Style::ALL {
            for bits in 0..32u8 {
                let b = |n: u8| bits & (1 << n) != 0;
                let mut f = Form { style, weekday: b(0), seconds: b(1), time: b(2), half: b(3), month_first: b(4) };
                let mut steps = 0;
                loop {
                    let slots: Vec<Slot> = f.slots().iter().map(|s| s.0).collect();
                    let used: Vec<Slot> = f.of(&AT, &LATER).iter().map(|p| p.0).collect();
                    assert_eq!(slots, used);
                    let Some(g) = f.shorter() else { break };
                    (f, steps) = (g, steps + 1);
                }
                assert!(steps < 6);
            }
        }
    }

    #[test]
    fn what_a_locale_says() {
        assert_eq!(["%I:%M:%S  %Z", "%r", "%H:%M:%S", "%T"].map(twelve), [true, true, false, false]);
        assert_eq!(
            ["%m/%d/%Y", "%D", "%d/%m/%y", "%Y-%m-%d", "%d.%m.%Y"].map(month_leads),
            [true, true, false, false, false]
        );
    }

    #[test]
    fn kept_in_the_settings() {
        for clock in [Clock::Desktop, Clock::H12, Clock::H24] {
            for style in Style::ALL {
                let d = Dates { style, weekday: true, seconds: clock == Clock::H12, clock };
                assert_eq!(Dates::parse(&d.text()), d);
            }
        }
        assert_eq!(Dates::parse("what ever"), Dates::default());
        let f = Dates { clock: Clock::Desktop, ..Default::default() };
        assert_eq!((f.form(Some(true)).half, f.form(Some(false)).half), (false, true));
    }
}
