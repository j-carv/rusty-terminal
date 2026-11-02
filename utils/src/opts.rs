//! GNU-style option parsing: clustered short options (`-la`), attached or separate values
//! (`-n5`, `-n 5`, `--lines=5`, `--lines 5`), unique long-option prefixes, `--`, and options
//! mixed with operands (unless `permute` is false, as for `env` and `xargs`).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Arg {
    No,
    Req,
    /// Value only in the attached form (`--color=always`, `-Ccolumns` never).
    Opt,
}

/// One option. `id` is what the parser reports; short options use their own letter, long-only
/// options pick a private id (any char that is not a letter).
#[derive(Clone, Copy, Debug)]
pub struct Opt {
    pub short: char,
    pub long: &'static str,
    pub arg: Arg,
    pub id: char,
}

/// Flag with a short name and optionally a long one (`""` for none).
pub const fn flag(short: char, long: &'static str) -> Opt {
    Opt {
        short,
        long,
        arg: Arg::No,
        id: short,
    }
}

/// Option with a required value.
pub const fn val(short: char, long: &'static str) -> Opt {
    Opt {
        short,
        long,
        arg: Arg::Req,
        id: short,
    }
}

/// Option whose value is optional and only attached.
pub const fn optval(short: char, long: &'static str) -> Opt {
    Opt {
        short,
        long,
        arg: Arg::Opt,
        id: short,
    }
}

/// Long-only option, reported as `id`.
pub const fn long(id: char, name: &'static str, arg: Arg) -> Opt {
    Opt {
        short: '\0',
        long: name,
        arg,
        id,
    }
}

#[derive(Debug, Default)]
pub struct Parsed {
    /// Options in command-line order: `(id, value)`.
    pub opts: Vec<(char, Option<String>)>,
    /// Operands in order, with their index in the argument list.
    pub operands: Vec<(usize, String)>,
}

impl Parsed {
    pub fn has(&self, id: char) -> bool {
        self.opts.iter().any(|(i, _)| *i == id)
    }

    /// Value of the last occurrence of `id`.
    pub fn value(&self, id: char) -> Option<&str> {
        self.opts
            .iter()
            .rev()
            .find(|(i, _)| *i == id)
            .and_then(|(_, v)| v.as_deref())
    }

    /// All values of `id`, in order.
    pub fn values(&self, id: char) -> Vec<&str> {
        self.opts
            .iter()
            .filter(|(i, _)| *i == id)
            .filter_map(|(_, v)| v.as_deref())
            .collect()
    }

    pub fn operand_strings(&self) -> Vec<String> {
        self.operands.iter().map(|(_, s)| s.clone()).collect()
    }
}

/// Parses `args` (without the program name). The error is the GNU-style message without the
/// program name prefix.
pub fn parse(spec: &[Opt], args: &[String], permute: bool) -> Result<Parsed, String> {
    let mut p = Parsed::default();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            for (j, rest) in args.iter().enumerate().skip(i + 1) {
                p.operands.push((j, rest.clone()));
            }
            break;
        }
        if let Some(body) = a.strip_prefix("--") {
            i = parse_long(spec, args, i, body, &mut p)?;
        } else if a.len() > 1 && a.starts_with('-') {
            i = parse_short(spec, args, i, &mut p)?;
        } else {
            p.operands.push((i, a.clone()));
            if !permute {
                for (j, rest) in args.iter().enumerate().skip(i + 1) {
                    p.operands.push((j, rest.clone()));
                }
                break;
            }
            i += 1;
        }
    }
    Ok(p)
}

fn parse_long(
    spec: &[Opt],
    args: &[String],
    i: usize,
    body: &str,
    p: &mut Parsed,
) -> Result<usize, String> {
    let (name, attached) = match body.split_once('=') {
        Some((n, v)) => (n, Some(v.to_string())),
        None => (body, None),
    };
    let opt = find_long(spec, name)?;
    let mut next = i + 1;
    let value = match (opt.arg, attached) {
        (Arg::No, Some(_)) => {
            return Err(format!("option '--{}' doesn't allow an argument", opt.long))
        }
        (Arg::No, None) => None,
        (_, Some(v)) => Some(v),
        (Arg::Opt, None) => None,
        (Arg::Req, None) => match args.get(next) {
            Some(v) => {
                next += 1;
                Some(v.clone())
            }
            None => return Err(format!("option '--{}' requires an argument", opt.long)),
        },
    };
    p.opts.push((opt.id, value));
    Ok(next)
}

fn find_long<'a>(spec: &'a [Opt], name: &str) -> Result<&'a Opt, String> {
    if let Some(o) = spec.iter().find(|o| o.long == name) {
        return Ok(o);
    }
    let cands: Vec<&Opt> = spec
        .iter()
        .filter(|o| !o.long.is_empty() && o.long.starts_with(name))
        .collect();
    match cands.len() {
        0 => Err(format!("unrecognized option '--{name}'")),
        1 => Ok(cands[0]),
        _ if cands.iter().all(|o| o.id == cands[0].id) => Ok(cands[0]),
        _ => {
            let list: Vec<String> = cands.iter().map(|o| format!("'--{}'", o.long)).collect();
            Err(format!(
                "option '--{name}' is ambiguous; possibilities: {}",
                list.join(" ")
            ))
        }
    }
}

fn parse_short(spec: &[Opt], args: &[String], i: usize, p: &mut Parsed) -> Result<usize, String> {
    let a = &args[i];
    let mut next = i + 1;
    let chars: Vec<(usize, char)> = a.char_indices().skip(1).collect();
    let mut k = 0;
    while k < chars.len() {
        let (pos, c) = chars[k];
        let Some(opt) = spec.iter().find(|o| o.short == c) else {
            return Err(format!("invalid option -- '{c}'"));
        };
        k += 1;
        match opt.arg {
            Arg::No => p.opts.push((opt.id, None)),
            Arg::Opt => {
                // Attached value only: the rest of the cluster.
                let rest = &a[pos + c.len_utf8()..];
                p.opts
                    .push((opt.id, (!rest.is_empty()).then(|| rest.to_string())));
                break;
            }
            Arg::Req => {
                let rest = &a[pos + c.len_utf8()..];
                if !rest.is_empty() {
                    p.opts.push((opt.id, Some(rest.to_string())));
                } else if let Some(v) = args.get(next) {
                    p.opts.push((opt.id, Some(v.clone())));
                    next += 1;
                } else {
                    return Err(format!("option requires an argument -- '{c}'"));
                }
                break;
            }
        }
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEC: &[Opt] = &[
        flag('l', "long"),
        flag('a', "all"),
        val('n', "lines"),
        optval('c', "color"),
        long('\u{100}', "block-size", Arg::Req),
    ];

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn clusters_and_values() {
        let p = parse(SPEC, &v(&["-la", "x", "-n5", "y", "-n", "7"]), true).unwrap();
        assert_eq!(p.operand_strings(), ["x", "y"]);
        assert_eq!(p.values('n'), ["5", "7"]);
        assert!(p.has('l') && p.has('a'));
    }

    #[test]
    fn long_forms_and_prefix() {
        let p = parse(
            SPEC,
            &v(&["--lines=3", "--col", "--block", "9", "--", "-l"]),
            true,
        )
        .unwrap();
        assert_eq!(p.value('n'), Some("3"));
        assert!(p.has('c') && p.value('c').is_none());
        assert_eq!(p.value('\u{100}'), Some("9"));
        assert_eq!(p.operand_strings(), ["-l"]);
        assert_eq!(p.operands[0].0, 5);
    }

    #[test]
    fn errors() {
        assert_eq!(
            parse(SPEC, &v(&["-z"]), true).unwrap_err(),
            "invalid option -- 'z'"
        );
        assert!(parse(SPEC, &v(&["-n"]), true).is_err());
        assert!(parse(SPEC, &v(&["--long=1"]), true).is_err());
        assert!(parse(SPEC, &v(&["--bogus"]), true).is_err());
    }

    #[test]
    fn no_permute_stops_at_first_operand() {
        let p = parse(SPEC, &v(&["-l", "cmd", "-a"]), false).unwrap();
        assert_eq!(p.operand_strings(), ["cmd", "-a"]);
        assert!(!p.has('a'));
    }
}
