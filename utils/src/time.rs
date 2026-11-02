//! Calendar arithmetic, local time zone offset, `strftime` and a small date parser.
//! Names are English (the C locale), like the rest of the tools.

use crate::sys;

pub const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
pub const MONTHS: [&str; 12] = [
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

/// Broken-down time (already shifted to the wanted zone).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tm {
    pub year: i64,
    /// 1..=12
    pub mon: u32,
    pub day: u32,
    pub hour: u32,
    pub min: u32,
    pub sec: u32,
    /// 0 = Sunday
    pub wday: u32,
    /// 1..=366
    pub yday: u32,
    /// Offset from UTC in seconds.
    pub offset: i64,
    /// Seconds since the epoch (UTC).
    pub epoch: i64,
}

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Civil date of a day count since 1970-01-01.
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Breaks `epoch` down in the zone with the given UTC offset.
pub fn tm_at(epoch: i64, offset: i64) -> Tm {
    let local = epoch + offset;
    let days = local.div_euclid(86_400);
    let rem = local.rem_euclid(86_400);
    let (year, mon, day) = civil_from_days(days);
    let yday = (days - days_from_civil(year, 1, 1) + 1) as u32;
    Tm {
        year,
        mon,
        day,
        hour: (rem / 3600) as u32,
        min: (rem % 3600 / 60) as u32,
        sec: (rem % 60) as u32,
        wday: (days + 4).rem_euclid(7) as u32,
        yday,
        offset,
        epoch,
    }
}

pub fn utc(epoch: i64) -> Tm {
    tm_at(epoch, 0)
}

/// Local time (the `TZ` of the process; the Windows time zone on Windows).
pub fn local(epoch: i64) -> Tm {
    tm_at(epoch, local_offset(epoch))
}

/// Local UTC offset. `TZ=UTC`-style overrides are honoured on every OS so tests are stable.
pub fn local_offset(epoch: i64) -> i64 {
    if let Ok(tz) = std::env::var("TZ") {
        if let Some(off) = parse_tz(&tz) {
            return off;
        }
    }
    sys::local_offset(epoch)
}

/// Fixed-offset `TZ` values understood without a time zone database: `UTC` and `GMT`.
fn parse_tz(tz: &str) -> Option<i64> {
    let t = tz.trim_start_matches(':');
    matches!(t, "UTC" | "UTC0" | "GMT" | "GMT0" | "Z" | "Etc/UTC").then_some(0)
}

/// Composes an epoch from a civil date/time and a UTC offset.
pub fn epoch_of(y: i64, mo: u32, d: u32, h: u32, mi: u32, s: u32, offset: i64) -> i64 {
    days_from_civil(y, mo, d) * 86_400 + h as i64 * 3600 + mi as i64 * 60 + s as i64 - offset
}

/// Local civil time -> epoch, resolving the offset with the zone rules at that time.
pub fn local_epoch(y: i64, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> i64 {
    let guess = epoch_of(y, mo, d, h, mi, s, 0);
    let off = local_offset(guess - local_offset(guess));
    guess - off
}

fn zone_name(tm: &Tm) -> String {
    if tm.offset == 0 {
        "UTC".to_string()
    } else {
        let a = tm.offset.abs();
        let sign = if tm.offset < 0 { '-' } else { '+' };
        if a % 3600 == 0 {
            format!("{sign}{:02}", a / 3600)
        } else {
            format!("{sign}{:02}{:02}", a / 3600, a % 3600 / 60)
        }
    }
}

fn iso_week(tm: &Tm) -> (i64, u32) {
    let isowd = if tm.wday == 0 { 7 } else { tm.wday as i64 };
    let week = (tm.yday as i64 - isowd + 10) / 7;
    if week < 1 {
        return (tm.year - 1, weeks_in_year(tm.year - 1));
    }
    if week as u32 > weeks_in_year(tm.year) {
        return (tm.year + 1, 1);
    }
    (tm.year, week as u32)
}

fn weeks_in_year(y: i64) -> u32 {
    let p = |y: i64| (y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400)).rem_euclid(7);
    if p(y) == 4 || p(y - 1) == 3 {
        53
    } else {
        52
    }
}

/// `strftime` with the GNU `date` flags (`-`, `_`, `0`, `^`, `#`) and field widths.
pub fn format(fmt: &str, tm: &Tm, nanos: u32) -> String {
    let mut out = String::new();
    let mut chars = fmt.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        let mut pad: Option<char> = None;
        let mut upper = false;
        let mut colons = 0;
        while let Some(&f) = chars.peek() {
            match f {
                '-' | '_' | '0' => pad = Some(f),
                '^' | '#' => upper = true,
                ':' => colons += 1,
                _ => break,
            }
            chars.next();
        }
        let mut width = String::new();
        while let Some(&d) = chars.peek() {
            if !d.is_ascii_digit() {
                break;
            }
            width.push(d);
            chars.next();
        }
        let Some(spec) = chars.next() else {
            out.push('%');
            break;
        };
        let w: Option<usize> = width.parse().ok();
        let piece = field(spec, tm, nanos, pad, w, colons);
        let piece = match piece {
            Some(p) => p,
            None => {
                out.push('%');
                out.push(spec);
                continue;
            }
        };
        let piece = if upper { piece.to_uppercase() } else { piece };
        match w {
            Some(k) if pad != Some('-') && piece.chars().count() < k => {
                let fill = if pad == Some('0') { '0' } else { ' ' };
                out.extend(std::iter::repeat_n(fill, k - piece.chars().count()));
                out.push_str(&piece);
            }
            _ => out.push_str(&piece),
        }
    }
    out
}

/// Number formatted with the default pad char and width, overridden by flags.
fn num(v: i64, def_width: usize, def_pad: char, pad: Option<char>, w: Option<usize>) -> String {
    let (pc, width) = match pad {
        Some('-') => (' ', 0),
        Some('_') => (' ', w.unwrap_or(def_width)),
        Some('0') => ('0', w.unwrap_or(def_width)),
        _ => (def_pad, w.unwrap_or(def_width)),
    };
    let s = v.abs().to_string();
    let neg = v < 0;
    let len = s.len() + neg as usize;
    let fill = width.saturating_sub(len);
    if pc == '0' {
        format!("{}{}{}", if neg { "-" } else { "" }, "0".repeat(fill), s)
    } else {
        format!("{}{}{}", " ".repeat(fill), if neg { "-" } else { "" }, s)
    }
}

fn field(
    spec: char,
    tm: &Tm,
    nanos: u32,
    pad: Option<char>,
    w: Option<usize>,
    colons: usize,
) -> Option<String> {
    let n = |v: i64, dw: usize, dp: char| num(v, dw, dp, pad, w);
    let h12 = if tm.hour.is_multiple_of(12) {
        12
    } else {
        tm.hour % 12
    };
    Some(match spec {
        '%' => "%".into(),
        'n' => "\n".into(),
        't' => "\t".into(),
        'Y' => n(tm.year, 1, '0'),
        'C' => n(tm.year.div_euclid(100), 2, '0'),
        'y' => n(tm.year.rem_euclid(100), 2, '0'),
        'm' => n(tm.mon as i64, 2, '0'),
        'd' => n(tm.day as i64, 2, '0'),
        'e' => n(tm.day as i64, 2, ' '),
        'H' => n(tm.hour as i64, 2, '0'),
        'k' => n(tm.hour as i64, 2, ' '),
        'I' => n(h12 as i64, 2, '0'),
        'l' => n(h12 as i64, 2, ' '),
        'M' => n(tm.min as i64, 2, '0'),
        'S' => n(tm.sec as i64, 2, '0'),
        'j' => n(tm.yday as i64, 3, '0'),
        'u' => n(if tm.wday == 0 { 7 } else { tm.wday } as i64, 1, '0'),
        'w' => n(tm.wday as i64, 1, '0'),
        's' => n(tm.epoch, 1, '0'),
        'N' => {
            let s = format!("{nanos:09}");
            match w {
                Some(k) if k < 9 => s[..k].to_string(),
                _ => s,
            }
        }
        'U' => n(
            ((tm.yday as i64 - 1 + 7 - tm.wday as i64) / 7).max(0),
            2,
            '0',
        ),
        'W' => n(
            ((tm.yday as i64 - 1 + 7 - ((tm.wday as i64 + 6) % 7)) / 7).max(0),
            2,
            '0',
        ),
        'V' => n(iso_week(tm).1 as i64, 2, '0'),
        'G' => n(iso_week(tm).0, 1, '0'),
        'g' => n(iso_week(tm).0.rem_euclid(100), 2, '0'),
        'q' => ((tm.mon - 1) / 3 + 1).to_string(),
        'a' => DAYS[tm.wday as usize][..3].to_string(),
        'A' => DAYS[tm.wday as usize].to_string(),
        'b' | 'h' => MONTHS[tm.mon as usize - 1][..3].to_string(),
        'B' => MONTHS[tm.mon as usize - 1].to_string(),
        'p' => if tm.hour < 12 { "AM" } else { "PM" }.into(),
        'P' => if tm.hour < 12 { "am" } else { "pm" }.into(),
        'Z' => zone_name(tm),
        'z' => {
            let a = tm.offset.abs();
            let sign = if tm.offset < 0 { '-' } else { '+' };
            match colons {
                0 => format!("{sign}{:02}{:02}", a / 3600, a % 3600 / 60),
                1 => format!("{sign}{:02}:{:02}", a / 3600, a % 3600 / 60),
                _ => format!("{sign}{:02}:{:02}:{:02}", a / 3600, a % 3600 / 60, a % 60),
            }
        }
        'D' => format("%m/%d/%y", tm, nanos),
        'F' => format("%Y-%m-%d", tm, nanos),
        'T' => format("%H:%M:%S", tm, nanos),
        'R' => format("%H:%M", tm, nanos),
        'r' => format("%I:%M:%S %p", tm, nanos),
        'x' => format("%m/%d/%y", tm, nanos),
        'X' => format("%H:%M:%S", tm, nanos),
        'c' => format("%a %b %e %H:%M:%S %Y", tm, nanos),
        _ => return None,
    })
}

/// Parses the date strings `date -d` and `touch -d` accept in everyday use:
/// `@SECONDS`, `now`, `today`, `yesterday`, `tomorrow`, `YYYY-MM-DD`, `YYYY-MM-DD HH:MM[:SS]`
/// (also with `T`, a `Z` or `+HH:MM` suffix), `MM/DD/YYYY`, and relative parts such as
/// `3 days ago`, `+2 hours`, `next week`. Without an explicit zone the time is local
/// (or UTC when `utc_mode`).
pub fn parse_date(s: &str, now: i64, utc_mode: bool) -> Option<i64> {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix('@') {
        return rest.parse::<f64>().ok().map(|v| v.floor() as i64);
    }
    let words: Vec<&str> = s.split_whitespace().collect();
    let off_at = |y, mo, d, h, mi, sec| {
        if utc_mode {
            epoch_of(y, mo, d, h, mi, sec, 0)
        } else {
            local_epoch(y, mo, d, h, mi, sec)
        }
    };
    let mut rel: Vec<(i64, &str)> = Vec::new();
    let mut i = 0;
    let mut have_time = false;
    let mut explicit_zone: Option<i64> = None;
    let mut date_part: Option<(i64, u32, u32)> = None;
    let mut time_part = (0u32, 0u32, 0u32);
    let off_now = if utc_mode { 0 } else { local_offset(now) };
    while i < words.len() {
        let w = words[i];
        let lw = w.to_ascii_lowercase();
        if let Some((d, t, z)) = parse_iso(w) {
            date_part = Some(d);
            if let Some(t) = t {
                time_part = t;
                have_time = true;
            }
            explicit_zone = z.or(explicit_zone);
        } else if let Some(d) = parse_us_date(w) {
            date_part = Some(d);
        } else if let Some(t) = parse_clock(w) {
            time_part = t;
            have_time = true;
        } else if matches!(lw.as_str(), "now" | "today") {
        } else if lw == "yesterday" || lw == "tomorrow" {
            rel.push((if lw == "yesterday" { -1 } else { 1 }, "day"));
        } else if lw == "midnight" || lw == "noon" {
            time_part = (if lw == "noon" { 12 } else { 0 }, 0, 0);
            have_time = true;
        } else if matches!(lw.as_str(), "utc" | "gmt" | "z") {
            explicit_zone = Some(0);
        } else if let Some((n, unit_i)) = relative(&words, i) {
            let mut n = n;
            let mut used = unit_i + 1;
            if words
                .get(used)
                .is_some_and(|x| x.eq_ignore_ascii_case("ago"))
            {
                n = -n;
                used += 1;
            }
            rel.push((n, words[unit_i]));
            i = used;
            continue;
        } else {
            return None;
        }
        i += 1;
    }
    let epoch = if date_part.is_none() && !have_time {
        now
    } else {
        let (y, mo, d) = date_part.unwrap_or_else(|| {
            let t = tm_at(now, off_now);
            (t.year, t.mon, t.day)
        });
        let (h, mi, sec) = time_part;
        match explicit_zone {
            Some(z) => epoch_of(y, mo, d, h, mi, sec, z),
            None => off_at(y, mo, d, h, mi, sec),
        }
    };
    let off = if explicit_zone == Some(0) && utc_mode {
        0
    } else {
        off_now
    };
    rel.into_iter()
        .try_fold(epoch, |e, (n, unit)| add_units(e, unit, n, off))
}

type IsoParts = ((i64, u32, u32), Option<(u32, u32, u32)>, Option<i64>);

fn parse_iso(w: &str) -> Option<IsoParts> {
    let (dpart, rest) = match w.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (w, None),
    };
    let mut it = dpart.split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let mo: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    if it.next().is_some() || !(1..=12).contains(&mo) || !(1..=31).contains(&d) || dpart.len() < 8 {
        return None;
    }
    let (time, zone) = match rest {
        Some(r) => {
            let (clock, zone) = split_zone(r);
            (Some(parse_clock(clock)?), zone)
        }
        None => (None, None),
    };
    Some(((y, mo, d), time, zone))
}

fn split_zone(s: &str) -> (&str, Option<i64>) {
    if let Some(c) = s.strip_suffix(['Z', 'z']) {
        return (c, Some(0));
    }
    if let Some(p) = s.rfind(['+', '-']) {
        let z = &s[p + 1..];
        let (h, m) = z.split_once(':').unwrap_or_else(|| {
            if z.len() == 4 {
                (&z[..2], &z[2..])
            } else {
                (z, "0")
            }
        });
        if let (Ok(h), Ok(m)) = (h.parse::<i64>(), m.parse::<i64>()) {
            let off = h * 3600 + m * 60;
            return (
                &s[..p],
                Some(if s.as_bytes()[p] == b'-' { -off } else { off }),
            );
        }
    }
    (s, None)
}

fn parse_clock(w: &str) -> Option<(u32, u32, u32)> {
    let lw = w.to_ascii_lowercase();
    let (body, pm) = if let Some(b) = lw.strip_suffix("pm") {
        (b.to_string(), Some(true))
    } else if let Some(b) = lw.strip_suffix("am") {
        (b.to_string(), Some(false))
    } else {
        (lw, None)
    };
    let mut it = body.split(':');
    let h: u32 = it.next()?.parse().ok()?;
    let m: u32 = match it.next() {
        Some(m) => m.parse().ok()?,
        None if pm.is_some() => 0,
        None => return None,
    };
    let s: u32 = match it.next() {
        Some(s) => s.split('.').next()?.parse().ok()?,
        None => 0,
    };
    if it.next().is_some() || m > 59 || s > 60 {
        return None;
    }
    let h = match pm {
        Some(true) if h < 12 => h + 12,
        Some(false) if h == 12 => 0,
        _ => h,
    };
    (h < 24).then_some((h, m, s))
}

fn parse_us_date(w: &str) -> Option<(i64, u32, u32)> {
    let mut it = w.split('/');
    let mo: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    let y: i64 = it.next()?.parse().ok()?;
    ((1..=12).contains(&mo) && (1..=31).contains(&d)).then_some((y, mo, d))
}

/// Recognises `[+-]N unit`, `N unit`, `next unit`, `last unit` starting at `i`;
/// returns the amount and the index of the unit word.
fn relative(words: &[&str], i: usize) -> Option<(i64, usize)> {
    let w = words[i].to_ascii_lowercase();
    match w.as_str() {
        "next" => unit_word(words.get(i + 1)?).map(|_| (1, i + 1)),
        "last" => unit_word(words.get(i + 1)?).map(|_| (-1, i + 1)),
        _ => {
            let n: i64 = w.trim_start_matches('+').parse().ok()?;
            unit_word(words.get(i + 1)?).map(|_| (n, i + 1))
        }
    }
}

fn unit_word(w: &str) -> Option<&'static str> {
    let w = w.to_ascii_lowercase();
    let w = w.trim_end_matches('s');
    Some(match w {
        "sec" | "second" => "second",
        "min" | "minute" => "minute",
        "hour" => "hour",
        "day" => "day",
        "week" => "week",
        "fortnight" => "fortnight",
        "month" => "month",
        "year" => "year",
        _ => return None,
    })
}

/// Adds `n` units. Days and larger go through the calendar (keeping the wall clock time, and a
/// day that does not exist rolls over: Jan 31 + 1 month = Mar 2 or 3), smaller ones add seconds.
fn add_units(epoch: i64, unit: &str, n: i64, off: i64) -> Option<i64> {
    let unit = unit_word(unit)?;
    let secs = match unit {
        "second" => Some(1),
        "minute" => Some(60),
        "hour" => Some(3600),
        _ => None,
    };
    if let Some(s) = secs {
        return Some(epoch + n * s);
    }
    let t = tm_at(epoch, off);
    let (y, mo, extra_days) = match unit {
        "day" => (t.year, t.mon, n),
        "week" => (t.year, t.mon, 7 * n),
        "fortnight" => (t.year, t.mon, 14 * n),
        _ => {
            let total = t.year * 12 + (t.mon as i64 - 1) + if unit == "month" { n } else { n * 12 };
            (total.div_euclid(12), (total.rem_euclid(12) + 1) as u32, 0)
        }
    };
    let days = days_from_civil(y, mo, 1) + t.day as i64 - 1 + extra_days;
    let wall = days * 86_400 + (t.hour * 3600 + t.min * 60 + t.sec) as i64;
    // Back from wall clock time to an instant in the zone of the original time.
    Some(if off == 0 {
        wall
    } else {
        wall - local_offset(wall - off)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_round_trip() {
        for d in [-100_000, -1, 0, 1, 59, 11_016, 19_000, 50_000] {
            let (y, m, dd) = civil_from_days(d);
            assert_eq!(days_from_civil(y, m, dd), d);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    }

    #[test]
    fn breakdown() {
        let t = utc(1_700_000_000);
        assert_eq!(
            (t.year, t.mon, t.day, t.hour, t.min, t.sec),
            (2023, 11, 14, 22, 13, 20)
        );
        assert_eq!(t.wday, 2);
        assert_eq!(t.yday, 318);
    }

    #[test]
    fn strftime() {
        let t = utc(1_700_000_000);
        assert_eq!(format("%Y-%m-%d %H:%M:%S", &t, 0), "2023-11-14 22:13:20");
        assert_eq!(
            format("%a %b %e %-d %j %p %I %s %%", &t, 0),
            "Tue Nov 14 14 318 PM 10 1700000000 %"
        );
        assert_eq!(
            format("%10A|%-m|%_m|%^a|%z|%:z|%Z", &t, 0),
            "   Tuesday|11|11|TUE|+0000|+00:00|UTC"
        );
        assert_eq!(format("%V %G", &utc(1_704_067_200), 0), "01 2024");
        assert_eq!(format("%V %G", &utc(1_609_459_200), 0), "53 2020");
    }

    #[test]
    fn parsing() {
        std::env::set_var("TZ", "UTC");
        assert_eq!(parse_date("@86400", 0, false), Some(86_400));
        assert_eq!(parse_date("2020-01-02", 0, true), Some(1_577_923_200));
        assert_eq!(
            parse_date("2020-01-02 03:04:05", 0, true),
            Some(1_577_923_200 + 11_045)
        );
        assert_eq!(
            parse_date("2020-01-02T03:04:05Z", 0, false),
            Some(1_577_923_200 + 11_045)
        );
        assert_eq!(
            parse_date("2020-01-02T03:04:05+01:00", 0, false),
            Some(1_577_923_200 + 11_045 - 3600)
        );
        assert_eq!(
            parse_date("2 days ago", 1_000_000, true),
            Some(1_000_000 - 172_800)
        );
        assert_eq!(
            parse_date("tomorrow", 1_700_000_000, true),
            Some(1_700_086_400)
        );
        assert_eq!(
            parse_date("2020-01-02 midnight", 5, true),
            Some(1_577_923_200)
        );
        assert_eq!(parse_date("nonsense", 0, true), None);
    }
}
