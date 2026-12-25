//! What a property holds. Values are stored and edited as text, a list of strings whatever the
//! kind, and read into a [`Value`] to compare, sort and show them.

use std::cmp::Ordering;
use std::fmt;

use serde::{Deserialize, Serialize};

/// How a property's values read and compare, which decides the operators a filter offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// One line of text.
    Text,
    /// Several lines of text (authors, genres); an item groups under each.
    List,
    Number,
    /// Seconds, shown as h:mm:ss.
    Duration,
    /// Bytes, shown as "1.4 GB".
    Size,
    /// A day, a month or a year, as precise as whoever wrote it was.
    Date,
    /// Seconds since midnight. No date or time zone.
    Time,
    /// Calendar date and wall time, to the minute. No time zone conversion.
    DateTime,
    /// Longer writing, line breaks and all. Searched and filtered by what it contains.
    Notes,
}

/// Longer than any title, short enough that a pasted chapter is refused.
const LINE_LIMIT: usize = 500;
/// Far past anything typed by hand, but not a pasted book: every note stays in memory.
const NOTE_LIMIT: usize = 20_000;

impl Kind {
    /// The kinds a custom property can have. The others are measured from files.
    pub const CUSTOM: [Kind; 7] =
        [Kind::Text, Kind::List, Kind::Number, Kind::Date, Kind::Time, Kind::DateTime, Kind::Notes];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Text => "Text",
            Kind::List => "List",
            Kind::Number => "Number",
            Kind::Duration => "Duration",
            Kind::Size => "Size",
            Kind::Date => "Date",
            Kind::Time => "Time",
            Kind::DateTime => "Date & time",
            Kind::Notes => "Notes",
        }
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            Kind::Text | Kind::List => "Value",
            Kind::Notes => "Write a note…",
            Kind::Number => "Number",
            Kind::Duration => "h:mm:ss",
            Kind::Size => "1.5 GB",
            Kind::Date => "YYYY-MM-DD, YYYY-MM or YYYY",
            Kind::Time => "HH:MM",
            Kind::DateTime => "YYYY-MM-DD HH:MM",
        }
    }

    /// Reads one stored or typed value. `None` when it isn't one of this kind.
    pub fn parse(self, input: &str) -> Option<Value> {
        let v = input.trim();
        if v.is_empty() {
            return None;
        }
        let number = |n: Option<f64>| n.filter(|n| n.is_finite()).map(Value::Number);
        match self {
            Kind::Text | Kind::Notes => Some(Value::Text(v.to_owned())),
            Kind::List => Some(Value::List(vec![v.to_owned()])),
            Kind::Number => number(v.parse().ok()),
            Kind::Duration => number(parse_duration(v)),
            Kind::Size => number(parse_size(v)),
            Kind::Date => PartialDate::parse(v).map(Value::Date),
            Kind::Time => number(parse_time(v).map(|s| s as f64)),
            Kind::DateTime => {
                let (date, time) = v.split_once([' ', 'T'])?;
                let day = PartialDate::parse(date).filter(|d| d.day.is_some())?;
                number(Some((day.start() + parse_time(time)?) as f64))
            }
        }
    }

    /// Reads stored values. Ones that don't fit the kind are left out, and a single-value kind
    /// takes the first.
    pub fn read(self, stored: &[String]) -> Value {
        if self == Kind::List {
            let items: Vec<String> = stored.iter().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect();
            return if items.is_empty() { Value::None } else { Value::List(items) };
        }
        stored.iter().find_map(|s| self.parse(s)).unwrap_or(Value::None)
    }

    /// A typed value as it's stored: checked, trimmed and spelled one way ("9.50" is "9.5").
    pub fn normalize(self, input: &str) -> Result<String, String> {
        let limit = if self == Kind::Notes { NOTE_LIMIT } else { LINE_LIMIT };
        let text = input.replace("\r\n", "\n").replace('\r', "\n");
        let text = text.trim();
        if text.is_empty() || text.chars().count() > limit {
            return Err(format!("Enter between 1 and {limit} characters."));
        }
        if text.chars().any(|c| c.is_control() && !(self == Kind::Notes && matches!(c, '\n' | '\t'))) {
            return Err(if self == Kind::Notes { "Notes can only hold text." } else { "Use a single line." }.into());
        }
        match self {
            Kind::Text | Kind::List | Kind::Notes => Ok(text.to_owned()),
            // These round when shown, so they're kept as typed.
            Kind::Duration | Kind::Size if self.parse(text).is_some() => Ok(text.to_owned()),
            _ => self
                .parse(text)
                .map(|v| self.display(&v))
                .ok_or_else(|| format!("Enter a valid {} ({}).", self.label().to_lowercase(), self.placeholder())),
        }
    }

    /// Stored values as another kind stores them. `None` when that can't hold them.
    pub fn convert(self, to: Kind, stored: &[String]) -> Option<Vec<String>> {
        let value = self.read(stored);
        let shown = match &value {
            Value::None => return Some(Vec::new()),
            // Whole, where showing it runs its lines together.
            Value::Text(text) => text.clone(),
            value => self.display(value),
        };
        if to == Kind::List {
            // Several things in one line are why someone wants a list.
            let pieces: Vec<&str> = match self {
                Kind::List => return Some(stored.to_vec()),
                Kind::Text => shown.split(',').collect(),
                Kind::Notes => shown.lines().collect(),
                _ => vec![&shown],
            };
            let mut out: Vec<String> = Vec::new();
            for piece in pieces.into_iter().filter(|p| !p.trim().is_empty()) {
                let piece = to.normalize(piece).ok()?;
                if !out.iter().any(|o| text_key(o) == text_key(&piece)) {
                    out.push(piece);
                }
            }
            return Some(out);
        }
        // Several can't be one number or date.
        if value.texts().len() > 1 && !matches!(to, Kind::Text | Kind::Notes) {
            return None;
        }
        let as_one = match (self, to) {
            (Kind::Notes, Kind::Text) => self.display(&value),
            (Kind::Date, Kind::DateTime) => format!("{shown} 00:00"),
            (Kind::DateTime, Kind::Date) => shown.split(' ').next()?.to_owned(),
            (Kind::DateTime, Kind::Time) => shown.split(' ').nth(1)?.to_owned(),
            _ => shown,
        };
        to.normalize(&as_one).ok().map(|v| vec![v])
    }

    pub fn display(self, value: &Value) -> String {
        match value {
            Value::None => String::new(),
            // A note's lines run together where there's only room for one.
            Value::Text(s) if self == Kind::Notes => s.split_whitespace().collect::<Vec<_>>().join(" "),
            Value::Text(s) => s.clone(),
            Value::List(items) => items.join(", "),
            Value::Date(d) => d.to_string(),
            Value::Number(n) => match self {
                Kind::Duration => format_duration(*n),
                Kind::Size => format_size(*n),
                Kind::Time => format_time(*n as i64),
                Kind::DateTime => {
                    let secs = *n as i64;
                    format!("{} {}", PartialDate::from_unix(secs), format_time(secs))
                }
                // Negative zero reads as zero.
                _ => (if *n == 0.0 { 0.0 } else { *n }).to_string(),
            },
        }
    }
}

/// A property's value. Empty text and lists count as no value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    None,
    Text(String),
    List(Vec<String>),
    Number(f64),
    Date(PartialDate),
}

impl Value {
    pub fn is_none(&self) -> bool {
        matches!(self, Value::None)
    }

    /// The text in it: one piece, each of a list's, or none.
    pub fn texts(&self) -> &[String] {
        match self {
            Value::Text(s) => std::slice::from_ref(s),
            Value::List(items) => items,
            _ => &[],
        }
    }

    /// Ascending order: numbers by size, text ignoring case, and no value last.
    pub fn compare(&self, other: &Value) -> Ordering {
        match (self, other) {
            (Value::None, Value::None) => Ordering::Equal,
            (Value::None, _) => Ordering::Greater,
            (_, Value::None) => Ordering::Less,
            (Value::Number(a), Value::Number(b)) => a.total_cmp(b),
            (Value::Date(a), Value::Date(b)) => a.cmp(b),
            (a, b) => natural(&a.sort_text(), &b.sort_text()),
        }
    }

    fn sort_text(&self) -> String {
        self.texts().join(", ").to_lowercase()
    }
}

/// How text is matched: without case or surrounding space, in any script.
pub fn text_key(s: &str) -> String {
    s.trim().to_lowercase()
}

/// Text order with runs of digits compared as numbers, so "Book 2" sorts before "Book 10".
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let (da, db) = (digits(&mut a), digits(&mut b));
                let (ta, tb) = (da.trim_start_matches('0'), db.trim_start_matches('0'));
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) if x != y => return x.cmp(&y),
            _ => {
                a.next();
                b.next();
            }
        }
    }
}

fn digits(it: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut run = String::new();
    while let Some(c) = it.next_if(char::is_ascii_digit) {
        run.push(c);
    }
    run
}

const DAY: i64 = 86_400;

/// A date as precise as its source: "2025-09-26", "2024-04" or "2020". A less precise one sorts
/// before the dates it covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PartialDate {
    year: u32,
    month: Option<u32>,
    day: Option<u32>,
}

impl PartialDate {
    /// Reads "2025-09-26", with `/` or `.` between the parts too, and drops a time after it. A
    /// month or day that can't be one makes it no date.
    pub fn parse(s: &str) -> Option<PartialDate> {
        let date = s.trim().split(['T', ' ']).next()?;
        let mut parts = date.split(['-', '/', '.']);
        let mut next = |digits: std::ops::RangeInclusive<usize>| match parts.next() {
            None => Some(None),
            Some(p) if digits.contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()) => p.parse().ok().map(Some),
            Some(_) => None,
        };
        let (year, month, day): (u32, _, _) = (next(4..=4)??, next(1..=2)?, next(1..=2)?);
        if parts.next().is_some() || year < 1000 || month.is_some_and(|m| !(1..=12).contains(&m)) {
            return None;
        }
        if let (Some(m), Some(d)) = (month, day)
            && civil_from_days(days_from_civil(i64::from(year), m, d)) != (i64::from(year), m, d)
        {
            return None;
        }
        Some(PartialDate { year, month, day })
    }

    /// The day it is here `secs` after the Unix epoch.
    pub fn local(secs: i64) -> PartialDate {
        let at = chrono::DateTime::from_timestamp(secs, 0).map(|t| t.with_timezone(&chrono::Local));
        // Out of range, where a few hours don't matter.
        at.map_or_else(
            || PartialDate::from_unix(secs),
            |t| PartialDate::from_unix(t.naive_local().and_utc().timestamp()),
        )
    }

    /// The day (UTC) `secs` after the Unix epoch.
    pub fn from_unix(secs: i64) -> PartialDate {
        let (year, month, day) = civil_from_days(secs.div_euclid(DAY));
        PartialDate { year: year.clamp(1000, 9999) as u32, month: Some(month), day: Some(day) }
    }

    pub fn year(self) -> u32 {
        self.year
    }

    /// Seconds since the Unix epoch at the start of its first day.
    pub fn start(self) -> i64 {
        days_from_civil(i64::from(self.year), self.month.unwrap_or(1), self.day.unwrap_or(1)) * DAY
    }

    /// The start of the first day after it: "2020" ends where 2021 begins.
    pub fn end(self) -> i64 {
        let year = i64::from(self.year);
        match (self.month, self.day) {
            (_, Some(_)) => self.start() + DAY,
            (Some(12), None) | (None, None) => days_from_civil(year + 1, 1, 1) * DAY,
            (Some(m), None) => days_from_civil(year, m + 1, 1) * DAY,
        }
    }
}

impl fmt::Display for PartialDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}", self.year)?;
        for part in [self.month, self.day].into_iter().flatten() {
            write!(f, "-{part:02}")?;
        }
        Ok(())
    }
}

/// `h:mm:ss`, `m:ss` or plain seconds.
fn parse_duration(s: &str) -> Option<f64> {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    parts.iter().try_fold(0.0, |total, p| Some(total * 60.0 + p.trim().parse::<f64>().ok().filter(|n| *n >= 0.0)?))
}

fn format_duration(secs: f64) -> String {
    let s = secs.max(0.0) as u64;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, m, s) => format!("{m}:{s:02}"),
        (h, m, s) => format!("{h}:{m:02}:{s:02}"),
    }
}

const SIZES: [(&str, f64); 5] = [("TB", 1e12), ("GB", 1e9), ("MB", 1e6), ("KB", 1e3), ("B", 1.0)];

/// "1.5 GB", "700MB" or plain bytes, in powers of 1000 as file managers show them.
fn parse_size(s: &str) -> Option<f64> {
    let upper = s.to_uppercase();
    let (number, unit) =
        SIZES.iter().find_map(|(name, unit)| upper.strip_suffix(name).map(|n| (n, *unit))).unwrap_or((&upper, 1.0));
    number.trim().parse::<f64>().ok().filter(|n| *n >= 0.0).map(|n| n * unit)
}

fn format_size(bytes: f64) -> String {
    let (name, unit) = SIZES.into_iter().find(|(_, unit)| bytes >= *unit).unwrap_or(("B", 1.0));
    let n = bytes / unit;
    if unit == 1.0 || n >= 100.0 { format!("{n:.0} {name}") } else { format!("{n:.1} {name}") }
}

fn parse_time(s: &str) -> Option<i64> {
    let (h, m) = s.split_once(':')?;
    if h.len() != 2 || m.len() != 2 || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (h, m) = (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?);
    (h < 24 && m < 60).then_some(h * 3600 + m * 60)
}

fn format_time(secs: i64) -> String {
    let mins = secs.rem_euclid(DAY) / 60;
    format!("{:02}:{:02}", mins / 60, mins % 60)
}

/// Howard Hinnant's days-from-civil.
fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_keep_their_precision_and_know_what_they_cover() {
        let date = |s: &str| PartialDate::parse(s);
        for (input, shown) in [
            ("2025-09-26", "2025-09-26"),
            ("2025/9/6", "2025-09-06"),
            ("2025-09-26T00:00:00Z", "2025-09-26"),
            ("2024-04", "2024-04"),
            (" 2020 ", "2020"),
        ] {
            assert_eq!(date(input).unwrap().to_string(), shown);
        }
        for bad in ["", "soon", "0000", "20", "2023-02-30", "2024-13", "2024-1-1-1"] {
            assert_eq!(date(bad), None, "{bad}");
        }
        let d = |s: &str| date(s).unwrap();
        assert!(d("2020") < d("2020-01") && d("2020-01") < d("2020-01-01") && d("2020-12-31") < d("2021"));
        assert_eq!(d("2020").end(), d("2021").start());
        assert_eq!(d("2020-12").end(), d("2021-01-01").start());
        assert_eq!(d("2024-02").end(), d("2024-03").start());
        assert_eq!(PartialDate::from_unix(1_700_000_000).to_string(), "2023-11-14");
        // Noon in London is that day nearly everywhere.
        assert_eq!(PartialDate::local(1_699_963_200).to_string(), "2023-11-14");
        assert_eq!(d("2023-11-14").start(), 1_699_920_000);
    }

    #[test]
    fn typed_values_are_checked_and_spelled_one_way() {
        for (kind, input, stored) in [
            (Kind::Text, "  Winter ", "Winter"),
            (Kind::Number, "9.50", "9.5"),
            (Kind::Number, "-0", "0"),
            (Kind::Date, "2025/9/6", "2025-09-06"),
            (Kind::Time, "00:05", "00:05"),
            (Kind::DateTime, "1960-01-01T09:30", "1960-01-01 09:30"),
            (Kind::Notes, "a\r\nb", "a\nb"),
        ] {
            assert_eq!(kind.normalize(input).as_deref(), Ok(stored));
        }
        for (kind, bad) in [
            (Kind::Text, " "),
            (Kind::Text, "two\nlines"),
            (Kind::Number, "NaN"),
            (Kind::Date, "2025-02-29"),
            (Kind::Time, "24:01"),
            (Kind::DateTime, "2020 12:00"),
        ] {
            assert!(kind.normalize(bad).is_err(), "{kind:?} {bad:?}");
        }
    }

    #[test]
    fn values_change_kind_where_they_can() {
        use Kind::*;
        let of = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for (from, stored, to, want) in [
            (Text, &["calm, sad, Calm"][..], List, Some(&["calm", "sad"][..])),
            (List, &["calm", "sad"], Text, Some(&["calm, sad"])),
            (List, &["7"], Number, Some(&["7"])),
            (List, &["7", "8"], Number, None),
            (Notes, &["one\ntwo, three"], List, Some(&["one", "two, three"])),
            (Notes, &["one\ntwo"], Text, Some(&["one two"])),
            (Text, &["one"], Notes, Some(&["one"])),
            (Text, &["9.50"], Number, Some(&["9.5"])),
            (Text, &["soon"], Date, None),
            (Number, &["2020"], Date, Some(&["2020"])),
            (Date, &["2020"], DateTime, None),
            (Date, &["2020-01-02"], DateTime, Some(&["2020-01-02 00:00"])),
            (DateTime, &["2020-01-02 09:30"], Date, Some(&["2020-01-02"])),
            (DateTime, &["2020-01-02 09:30"], Time, Some(&["09:30"])),
            (Text, &[], Number, Some(&[])),
        ] {
            assert_eq!(from.convert(to, &of(stored)), want.map(of), "{from:?} {stored:?} to {to:?}");
        }
    }

    #[test]
    fn measured_values_read_as_people_write_them() {
        let shown = |kind: Kind, s: &str| kind.display(&kind.read(&[s.to_owned()]));
        assert_eq!(shown(Kind::Duration, "7384.5"), "2:03:04");
        assert_eq!(shown(Kind::Duration, "2:03:04"), "2:03:04");
        assert_eq!(shown(Kind::Duration, "65"), "1:05");
        assert_eq!(shown(Kind::Size, "1400000000"), "1.4 GB");
        assert_eq!(shown(Kind::Size, "700mb"), "700 MB");
        assert_eq!(shown(Kind::Size, "12"), "12 B");
        assert_eq!(Kind::Number.read(&["soon".into(), "3".into()]), Value::Number(3.0));
        assert_eq!(Kind::List.read(&[" ".into()]), Value::None);
    }

    #[test]
    fn text_compares_naturally_and_ignores_case() {
        let t = |s: &str| Value::Text(s.into());
        assert_eq!(t("Book 2").compare(&t("book 10")), Ordering::Less);
        assert_eq!(t("abba").compare(&t("ABBA")), Ordering::Equal);
        assert_eq!(t("b").compare(&Value::None), Ordering::Less);
    }
}
