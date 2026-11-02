//! `date`: `+FORMAT` (GNU `strftime` flags), `-u`, `-d STRING`, `-r FILE`, `-I[FMT]`, `-R`,
//! `--rfc-3339=FMT`. The zone name of a non-UTC zone is shown as an offset (`-03`).

use crate::ctx::Ctx;
use crate::fsx::{self, Time};
use crate::opts::{self, flag, long, optval, val, Arg, Opt};
use crate::time as tm;

const SPEC: &[Opt] = &[
    flag('u', "utc"),
    flag('u', "universal"),
    val('d', "date"),
    val('r', "reference"),
    optval('I', ""),
    long('\u{100}', "iso-8601", Arg::Opt),
    flag('R', "rfc-email"),
    long('\u{101}', "rfc-3339", Arg::Req),
    val('s', "set"),
];

fn iso_format(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "date" => "%Y-%m-%d",
        "hours" => "%Y-%m-%dT%H%:z",
        "minutes" => "%Y-%m-%dT%H:%M%:z",
        "seconds" => "%Y-%m-%dT%H:%M:%S%:z",
        "ns" => "%Y-%m-%dT%H:%M:%S,%N%:z",
        _ => return None,
    })
}

fn rfc3339_format(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "date" => "%Y-%m-%d",
        "seconds" => "%Y-%m-%d %H:%M:%S%:z",
        "ns" => "%Y-%m-%d %H:%M:%S.%N%:z",
        _ => return None,
    })
}

/// `@SECONDS[.FRACTION]` keeps the fraction (for `%N`).
fn parse_epoch(s: &str) -> Option<Time> {
    let body = s.trim().strip_prefix('@')?;
    let (int, frac) = body.split_once('.').unwrap_or((body, ""));
    let secs: i64 = int.parse().ok()?;
    if !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let digits: String = frac.chars().chain(std::iter::repeat('0')).take(9).collect();
    let nanos: u32 = digits.parse().ok()?;
    // Negative times with a fraction count the fraction forward from the second below.
    Some(if secs < 0 && nanos > 0 {
        Time {
            secs: secs - 1,
            nanos: 1_000_000_000 - nanos,
        }
    } else {
        Time { secs, nanos }
    })
}

pub fn run(c: &mut Ctx, args: Vec<String>) -> i32 {
    let p = match opts::parse(SPEC, &args, true) {
        Ok(p) => p,
        Err(e) => return c.usage(e, 1),
    };
    if p.has('s') {
        c.error("cannot set date: Operation not permitted");
        return 1;
    }
    let utc = p.has('u');
    let ops = p.operand_strings();
    let mut fmt = "%a %b %e %H:%M:%S %Z %Y".to_string();
    if let Some(f) = ops.first() {
        match f.strip_prefix('+') {
            Some(f) => fmt = f.to_string(),
            None => return c.usage(format_args!("invalid date '{f}'"), 1),
        }
    }
    if ops.len() > 1 {
        return c.usage(format_args!("extra operand '{}'", ops[1]), 1);
    }
    let formats = usize::from(!ops.is_empty())
        + p.opts
            .iter()
            .filter(|(i, _)| matches!(i, 'I' | '\u{100}' | 'R' | '\u{101}'))
            .count();
    if formats > 1 {
        return c.usage("multiple output formats specified", 1);
    }
    for (id, v) in &p.opts {
        let chosen = match id {
            'I' | '\u{100}' => iso_format(v.as_deref().unwrap_or("date")).ok_or_else(|| {
                format!(
                    "invalid argument '{}' for '--iso-8601'",
                    v.as_deref().unwrap_or("")
                )
            }),
            '\u{101}' => rfc3339_format(v.as_deref().unwrap_or("")).ok_or_else(|| {
                format!(
                    "invalid argument '{}' for '--rfc-3339'",
                    v.as_deref().unwrap_or("")
                )
            }),
            'R' => Ok("%a, %d %b %Y %H:%M:%S %z"),
            _ => continue,
        };
        match chosen {
            Ok(f) => fmt = f.to_string(),
            Err(e) => return c.usage(e, 1),
        }
    }
    let now = Time::now();
    let when = if let Some(s) = p.value('d') {
        match parse_epoch(s)
            .or_else(|| tm::parse_date(s, now.secs, utc).map(|secs| Time { secs, nanos: 0 }))
        {
            Some(t) => t,
            None => return c.usage(format_args!("invalid date '{s}'"), 1),
        }
    } else if let Some(f) = p.value('r') {
        match fsx::stat(f) {
            Ok(i) => i.mtime,
            Err(e) => {
                c.error(format_args!("{f}: {}", fsx::err_text(&e)));
                return 1;
            }
        }
    } else {
        now
    };
    let broken = if utc {
        tm::utc(when.secs)
    } else {
        tm::local(when.secs)
    };
    c.out.s(&tm::format(&fmt, &broken, when.nanos));
    c.out.s("\n");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_with_fraction() {
        assert_eq!(
            parse_epoch("@12.5"),
            Some(Time {
                secs: 12,
                nanos: 500_000_000
            })
        );
        assert_eq!(parse_epoch("@7"), Some(Time { secs: 7, nanos: 0 }));
        assert_eq!(
            parse_epoch("@-1.25"),
            Some(Time {
                secs: -2,
                nanos: 750_000_000
            })
        );
        assert_eq!(parse_epoch("12"), None);
        assert_eq!(parse_epoch("@1.x"), None);
    }

    #[test]
    fn iso_kinds() {
        assert_eq!(iso_format("date"), Some("%Y-%m-%d"));
        assert!(iso_format("days").is_none());
        assert_eq!(rfc3339_format("seconds"), Some("%Y-%m-%d %H:%M:%S%:z"));
        assert!(rfc3339_format("hours").is_none());
    }
}
