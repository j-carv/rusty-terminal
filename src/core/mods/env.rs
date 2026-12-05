//! Small pure helpers behind `rusty.time`, `rusty.path`, `rusty.str` and `rusty.env`
//! (docs/MODS.md 9.5, 9.6 and 9.11). The host reads the clock and the environment; the rules
//! are here.

use super::value::Value;
use crate::core::width::char_width;

/// A local date and time. `wday` counts from 1 = Sunday.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub year: u32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub min: u32,
    pub sec: u32,
    pub wday: u32,
}

const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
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
/// Longest format text and longest result of [`Clock::format`], in bytes.
const FORMAT_MAX: usize = 256;

/// The day of the week of a date, 1 = Sunday (Sakamoto's method).
pub fn weekday(year: u32, month: u32, day: u32) -> u32 {
    const SHIFT: [u32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let month = month.clamp(1, 12);
    let y = if month < 3 {
        year.saturating_sub(1)
    } else {
        year
    };
    (y + y / 4 - y / 100 + y / 400 + SHIFT[(month - 1) as usize] + day) % 7 + 1
}

impl Clock {
    /// Day of the year, from 1.
    pub fn yday(&self) -> u32 {
        let divides = |n: u32| self.year.is_multiple_of(n);
        let leap = divides(4) && (!divides(100) || divides(400));
        let before: u32 = (1..self.month.clamp(1, 12))
            .map(|m| match m {
                2 if leap => 29,
                2 => 28,
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            })
            .sum();
        before + self.day
    }

    /// The table `rusty.time.now()` returns; `unix` is the seconds since 1970 (UTC).
    pub fn to_value(&self, unix: u64) -> Value {
        let field = |name: &str, n: u32| (name.to_string(), Value::Number(f64::from(n)));
        Value::Map(vec![
            field("year", self.year),
            field("month", self.month),
            field("day", self.day),
            field("hour", self.hour),
            field("min", self.min),
            field("sec", self.sec),
            field("wday", self.wday),
            field("yday", self.yday()),
            ("unix".to_string(), Value::Number(unix as f64)),
        ])
    }

    /// A clock from a table with the fields of [`Clock::to_value`]; a missing or odd field is an
    /// error naming it. `wday` may be absent (then it is 1).
    pub fn from_value(value: &Value) -> Result<Clock, String> {
        let Value::Map(fields) = value else {
            return Err("a time table expected".into());
        };
        let get = |name: &str, min: u32, max: u32, or: Option<u32>| {
            let found = fields.iter().find(|(k, _)| k == name).map(|(_, v)| v);
            match (found, or) {
                (Some(Value::Number(n)), _)
                    if n.fract() == 0.0 && *n >= f64::from(min) && *n <= f64::from(max) =>
                {
                    Ok(*n as u32)
                }
                (None, Some(or)) => Ok(or),
                _ => Err(format!("time field `{name}` must be from {min} to {max}")),
            }
        };
        Ok(Clock {
            year: get("year", 1, 9999, None)?,
            month: get("month", 1, 12, None)?,
            day: get("day", 1, 31, None)?,
            hour: get("hour", 0, 23, Some(0))?,
            min: get("min", 0, 59, Some(0))?,
            sec: get("sec", 0, 60, Some(0))?,
            wday: get("wday", 1, 7, Some(1))?,
        })
    }

    /// `strftime`, with `%Y %y %m %d %H %I %M %S %p %a %A %b %B %j %%`. Anything else after a
    /// `%` is an error, as is a format or a result over 256 bytes.
    pub fn format(&self, fmt: &str) -> Result<String, String> {
        if fmt.len() > FORMAT_MAX {
            return Err("format too long".into());
        }
        let day = DAYS[(self.wday.clamp(1, 7) - 1) as usize];
        let month = MONTHS[(self.month.clamp(1, 12) - 1) as usize];
        let hour12 = match self.hour % 12 {
            0 => 12,
            h => h,
        };
        let mut out = String::new();
        let mut chars = fmt.chars();
        while let Some(c) = chars.next() {
            if c != '%' {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some('Y') => out.push_str(&self.year.to_string()),
                Some('y') => two(&mut out, self.year % 100),
                Some('m') => two(&mut out, self.month),
                Some('d') => two(&mut out, self.day),
                Some('H') => two(&mut out, self.hour),
                Some('I') => two(&mut out, hour12),
                Some('M') => two(&mut out, self.min),
                Some('S') => two(&mut out, self.sec),
                Some('p') => out.push_str(if self.hour < 12 { "AM" } else { "PM" }),
                Some('a') => out.push_str(&day[..3]),
                Some('A') => out.push_str(day),
                Some('b') => out.push_str(&month[..3]),
                Some('B') => out.push_str(month),
                Some('j') => {
                    let yday = self.yday();
                    out.push(char::from(b'0' + (yday / 100 % 10) as u8));
                    two(&mut out, yday % 100);
                }
                Some('%') => out.push('%'),
                Some(other) => return Err(format!("unknown format `%{other}`")),
                None => return Err("format ends in `%`".into()),
            }
            if out.len() > FORMAT_MAX {
                return Err("formatted time too long".into());
            }
        }
        Ok(out)
    }
}

fn two(out: &mut String, n: u32) {
    out.push(char::from(b'0' + (n / 10 % 10) as u8));
    out.push(char::from(b'0' + (n % 10) as u8));
}

/// Whether an environment variable is kept from mods because of its name: it contains TOKEN,
/// SECRET, PASSWORD, PASS, KEY, CREDENTIAL or AUTH, in any letter case.
pub fn secret_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    ["TOKEN", "SECRET", "PASS", "KEY", "CREDENTIAL", "AUTH"]
        .iter()
        .any(|word| upper.contains(word))
}

fn is_sep(c: char) -> bool {
    c == '\\' || c == '/'
}

/// The parts joined with `\`. A part that is absolute (a drive, or a leading separator) starts
/// the path again; empty parts are skipped.
pub fn path_join(parts: &[&str]) -> String {
    let mut out = String::new();
    for part in parts.iter().filter(|p| !p.is_empty()) {
        let absolute = part.starts_with(is_sep) || part.as_bytes().get(1) == Some(&b':');
        if absolute {
            out.clear();
        } else if !out.is_empty() && !out.ends_with(is_sep) {
            out.push('\\');
        }
        out.push_str(part);
    }
    out
}

/// `path` without separators at its end (a root such as `C:\` keeps its own).
fn trimmed(path: &str) -> &str {
    let cut = path.trim_end_matches(is_sep);
    if cut.is_empty() || cut.ends_with(':') {
        &path[..(cut.len() + 1).min(path.len())]
    } else {
        cut
    }
}

/// The last part of `path`: `C:\a\b.txt` gives `b.txt`, `C:\a\` gives `a`.
pub fn path_basename(path: &str) -> &str {
    let path = trimmed(path);
    match path.rfind(is_sep) {
        Some(at) => &path[at + 1..],
        None => path,
    }
}

/// `path` without its last part: `C:\a\b.txt` gives `C:\a`, `C:\a` gives `C:\`, a bare name
/// gives an empty text.
pub fn path_dirname(path: &str) -> &str {
    let path = trimmed(path);
    match path.rfind(is_sep) {
        Some(at) => trimmed(&path[..=at]),
        None => "",
    }
}

/// The width of `text` in cells.
pub fn width(text: &str) -> usize {
    text.chars().map(|c| usize::from(char_width(c))).sum()
}

/// `text` cut to fit `cells` cells. When it was cut, `ellipsis` ends it and counts in the limit.
pub fn truncate(text: &str, cells: usize, ellipsis: &str) -> String {
    if width(text) <= cells {
        return text.to_string();
    }
    let room = cells.saturating_sub(width(ellipsis));
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        used += usize::from(char_width(c));
        if used > room {
            break;
        }
        out.push(c);
    }
    if width(ellipsis) <= cells {
        out.push_str(ellipsis);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: Clock = Clock {
        year: 2026,
        month: 3,
        day: 5,
        hour: 15,
        min: 4,
        sec: 9,
        wday: 5,
    };

    #[test]
    fn the_time_is_formatted_like_strftime() {
        assert_eq!(
            NOON.format("%Y-%m-%d %H:%M:%S").unwrap(),
            "2026-03-05 15:04:09"
        );
        assert_eq!(
            NOON.format("%I:%M %p, %a %b %d '%y").unwrap(),
            "03:04 PM, Thu Mar 05 '26"
        );
        assert_eq!(
            NOON.format("%A %B %j 100%%").unwrap(),
            "Thursday March 064 100%"
        );
        let midnight = Clock { hour: 0, ..NOON };
        assert_eq!(midnight.format("%I %p").unwrap(), "12 AM");
        assert!(NOON.format("%Q").unwrap_err().contains("%Q"));
        assert!(NOON.format("50%").is_err());
        assert!(NOON.format(&"%A".repeat(100)).is_err(), "result too long");
    }

    #[test]
    fn the_day_of_the_year_knows_leap_years() {
        let day = |year, month, day| {
            Clock {
                year,
                month,
                day,
                ..NOON
            }
            .yday()
        };
        assert_eq!(day(2026, 1, 1), 1);
        assert_eq!(day(2026, 12, 31), 365);
        assert_eq!(day(2024, 3, 1), 61);
        assert_eq!(day(2100, 3, 1), 60);
        assert_eq!(day(2000, 12, 31), 366);
    }

    #[test]
    fn the_day_of_the_week_comes_from_the_date() {
        assert_eq!(weekday(2026, 3, 5), 5, "a Thursday");
        assert_eq!(weekday(2000, 1, 1), 7, "a Saturday");
        assert_eq!(weekday(2024, 2, 29), 5);
        assert_eq!(weekday(1970, 1, 1), 5);
        assert_eq!(weekday(2026, 12, 6), 1, "a Sunday");
    }

    #[test]
    fn a_time_table_goes_both_ways() {
        let table = NOON.to_value(1_772_722_649);
        assert_eq!(Clock::from_value(&table).unwrap(), NOON);
        let Value::Map(fields) = &table else { panic!() };
        assert!(fields.contains(&("yday".to_string(), Value::Number(64.0))));
        let date = Value::Map(vec![
            ("year".into(), Value::Number(2026.0)),
            ("month".into(), Value::Number(13.0)),
            ("day".into(), Value::Number(1.0)),
        ]);
        assert!(Clock::from_value(&date).unwrap_err().contains("`month`"));
        assert!(Clock::from_value(&Value::Nil).is_err());
    }

    #[test]
    fn names_that_look_like_secrets_are_kept_from_mods() {
        for name in [
            "GITHUB_TOKEN",
            "aws_secret",
            "DB_PASSWORD",
            "PASS",
            "ApiKey",
            "AUTH_URL",
        ] {
            assert!(secret_name(name), "{name}");
        }
        for name in ["PATH", "USERPROFILE", "TERM", "EDITOR"] {
            assert!(!secret_name(name), "{name}");
        }
    }

    #[test]
    fn paths_are_joined_and_split_the_way_the_system_writes_them() {
        assert_eq!(path_join(&["C:\\a", "b", "c.txt"]), "C:\\a\\b\\c.txt");
        assert_eq!(path_join(&["C:\\a\\", "b"]), "C:\\a\\b");
        assert_eq!(path_join(&["a", "", "D:\\x", "y"]), "D:\\x\\y");
        assert_eq!(path_join(&[]), "");
        assert_eq!(path_basename("C:\\a\\b.txt"), "b.txt");
        assert_eq!(path_basename("C:/a/b/"), "b");
        assert_eq!(path_basename("name"), "name");
        assert_eq!(path_dirname("C:\\a\\b.txt"), "C:\\a");
        assert_eq!(path_dirname("C:\\a"), "C:\\");
        assert_eq!(path_dirname("C:\\"), "C:\\");
        assert_eq!(path_dirname("name"), "");
        assert_eq!(path_dirname("\\\\server\\share\\x"), "\\\\server\\share");
    }

    #[test]
    fn text_is_measured_and_cut_in_cells() {
        assert_eq!(width("abc"), 3);
        assert_eq!(width("日本"), 4);
        assert_eq!(truncate("hello", 10, "…"), "hello");
        assert_eq!(truncate("hello world", 8, "…"), "hello w…");
        assert_eq!(truncate("日本語のテキスト", 7, "..."), "日本...");
        assert_eq!(truncate("hello", 3, ""), "hel");
        assert_eq!(truncate("hello", 0, "…"), "");
    }
}
