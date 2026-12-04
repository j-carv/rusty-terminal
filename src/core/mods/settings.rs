//! The settings a mod declares in `mod.ini` (`[setting.<key>]`, docs/MODS.md 4.2) and the values
//! the user gave them in `rusty.conf` (`[mods.<name>]`).
//!
//! A declaration has a type, a default and a label; [`Setting::read`] turns the user's text into
//! the value `rusty.settings.get` returns, falling back to the default (with a message) when the
//! text does not fit the type.

use super::value::Value;

/// Most settings one mod may declare.
pub const SETTINGS_MAX: usize = 32;
const KEY_MAX: usize = 32;
const LABEL_MAX: usize = 40;
const DESCRIPTION_MAX: usize = 160;
const TEXT_MAX: usize = 256;
const OPTIONS_MAX: usize = 16;

/// One declared setting.
#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub key: String,
    pub label: String,
    pub description: String,
    pub kind: Kind,
}

/// The type of a setting, with its default and limits.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Bool(bool),
    Int {
        default: i64,
        min: i64,
        max: i64,
    },
    Float {
        default: f64,
        min: f64,
        max: f64,
    },
    Text {
        default: String,
        max_length: usize,
    },
    /// `#rrggbb`, lower case.
    Color(String),
    Choice {
        default: String,
        options: Vec<String>,
    },
}

/// Whether `key` can name a setting: `a-z`, then `a-z`, `0-9` or `_`, at most 32 bytes.
pub fn valid_key(key: &str) -> bool {
    let rest = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_';
    key.len() <= KEY_MAX
        && key.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && key.bytes().all(rest)
}

/// Builds the setting `key` from the `name = value` lines of its section (`line` is where each
/// one is, for the messages). Every problem is returned, each with its line.
pub fn build(
    key: &str,
    entries: &[(usize, String, String)],
) -> Result<Setting, Vec<(usize, String)>> {
    let mut errors = Vec::new();
    let known = [
        "type",
        "default",
        "min",
        "max",
        "max_length",
        "options",
        "label",
        "description",
    ];
    for (line, name, _) in entries {
        if !known.contains(&name.as_str()) {
            errors.push((*line, format!("unknown key `{name}` in a setting")));
        }
    }
    let get = |name: &str| entries.iter().find(|(_, n, _)| n == name);
    let first = entries.first().map_or(0, |(line, _, _)| *line);
    let mut need = |name: &str| {
        let found = get(name);
        if found.is_none() {
            errors.push((first, format!("setting `{key}` needs `{name}`")));
        }
        found.map(|(line, _, value)| (*line, value.as_str()))
    };
    let kind = need("type");
    let default = need("default");
    let label = need("label").map(|(_, v)| v).unwrap_or_default();
    let description = need("description").map(|(_, v)| v).unwrap_or_default();
    if label.chars().count() > LABEL_MAX || description.chars().count() > DESCRIPTION_MAX {
        errors.push((
            first,
            format!("setting `{key}`: label or description too long"),
        ));
    }
    let text_of = |name: &str| get(name).map(|(_, _, v)| v.as_str());
    let built = match (kind, default) {
        (Some((line, kind)), Some((at, default))) => {
            let limits = Limits {
                min: text_of("min"),
                max: text_of("max"),
                max_length: text_of("max_length"),
                options: text_of("options"),
            };
            match kind_of(kind, default, &limits) {
                Ok(kind) => Some(kind),
                Err(Bad::Type) => {
                    let message = "`type` must be bool, int, float, text, color or choice";
                    errors.push((line, message.to_string()));
                    None
                }
                Err(Bad::Value(message)) => {
                    errors.push((at, format!("setting `{key}`: {message}")));
                    None
                }
            }
        }
        _ => None,
    };
    match built {
        Some(kind) if errors.is_empty() => Ok(Setting {
            key: key.to_string(),
            label: label.to_string(),
            description: description.to_string(),
            kind,
        }),
        _ => Err(errors),
    }
}

struct Limits<'a> {
    min: Option<&'a str>,
    max: Option<&'a str>,
    max_length: Option<&'a str>,
    options: Option<&'a str>,
}

enum Bad {
    Type,
    Value(String),
}

fn bad<T>(message: &str) -> Result<T, Bad> {
    Err(Bad::Value(message.to_string()))
}

fn kind_of(kind: &str, default: &str, limits: &Limits) -> Result<Kind, Bad> {
    Ok(match kind {
        "bool" => Kind::Bool(
            boolean(default).ok_or(Bad::Value("`default` must be true or false".into()))?,
        ),
        "int" => {
            let number = |text: Option<&str>, or: i64| match text {
                None => Ok(or),
                Some(text) => {
                    integer(text).ok_or(Bad::Value("`min` and `max` must be whole numbers".into()))
                }
            };
            let min = number(limits.min, i64::from(i32::MIN))?;
            let max = number(limits.max, i64::from(i32::MAX))?;
            let Some(default) = integer(default).filter(|d| min <= max && (min..=max).contains(d))
            else {
                return bad("`default` must be a whole number within min and max");
            };
            Kind::Int { default, min, max }
        }
        "float" => {
            let number = |text: Option<&str>, or: f64| match text {
                None => Ok(or),
                Some(text) => {
                    decimal(text).ok_or(Bad::Value("`min` and `max` must be numbers".into()))
                }
            };
            let min = number(limits.min, -1.0e9)?;
            let max = number(limits.max, 1.0e9)?;
            let Some(default) = decimal(default).filter(|d| min <= max && *d >= min && *d <= max)
            else {
                return bad("`default` must be a number within min and max");
            };
            Kind::Float { default, min, max }
        }
        "text" => {
            let max_length = match limits.max_length {
                None => TEXT_MAX,
                Some(text) => match integer(text) {
                    Some(n) if (1..=TEXT_MAX as i64).contains(&n) => n as usize,
                    _ => return bad("`max_length` must be from 1 to 256"),
                },
            };
            if default.chars().count() > max_length || default.chars().any(char::is_control) {
                return bad("`default` is longer than max_length");
            }
            Kind::Text {
                default: default.to_string(),
                max_length,
            }
        }
        "color" => Kind::Color(color(default).ok_or(Bad::Value(
            "`default` must be a colour such as #e8743b".into(),
        ))?),
        "choice" => {
            let options: Vec<String> = limits
                .options
                .unwrap_or("")
                .split(',')
                .map(|o| o.trim().to_string())
                .filter(|o| !o.is_empty())
                .collect();
            if options.is_empty() || options.len() > OPTIONS_MAX {
                return bad("`options` must list 1 to 16 values");
            }
            if !options.iter().any(|o| o == default) {
                return bad("`default` must be one of `options`");
            }
            Kind::Choice {
                default: default.to_string(),
                options,
            }
        }
        _ => return Err(Bad::Type),
    })
}

impl Setting {
    /// The default, as `rusty.settings.get` returns it.
    pub fn default_value(&self) -> Value {
        match &self.kind {
            Kind::Bool(b) => Value::Bool(*b),
            Kind::Int { default, .. } => Value::Number(*default as f64),
            Kind::Float { default, .. } => Value::Number(*default),
            Kind::Text { default, .. } | Kind::Choice { default, .. } => {
                Value::Str(default.clone())
            }
            Kind::Color(c) => Value::Str(c.clone()),
        }
    }

    /// The value for the user's text `raw` (`None`: not set). Text that does not fit gives the
    /// default and says why.
    pub fn read(&self, raw: Option<&str>) -> (Value, Option<String>) {
        let Some(raw) = raw else {
            return (self.default_value(), None);
        };
        let fit = match &self.kind {
            Kind::Bool(_) => boolean(raw).map(Value::Bool),
            Kind::Int { min, max, .. } => integer(raw)
                .filter(|n| (min..=max).contains(&n))
                .map(|n| Value::Number(n as f64)),
            Kind::Float { min, max, .. } => decimal(raw)
                .filter(|n| n >= min && n <= max)
                .map(Value::Number),
            Kind::Text { max_length, .. } => {
                let ok = raw.chars().count() <= *max_length && !raw.chars().any(char::is_control);
                ok.then(|| Value::Str(raw.to_string()))
            }
            Kind::Color(_) => color(raw).map(Value::Str),
            Kind::Choice { options, .. } => options
                .iter()
                .any(|o| o == raw)
                .then(|| Value::Str(raw.to_string())),
        };
        match fit {
            Some(value) => (value, None),
            None => {
                let why = format!(
                    "setting `{}`: `{raw}` does not fit, using the default",
                    self.key
                );
                (self.default_value(), Some(why))
            }
        }
    }
}

fn boolean(text: &str) -> Option<bool> {
    match text {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

/// A whole number of at most ten digits, with an optional minus sign.
fn integer(text: &str) -> Option<i64> {
    let digits = text.strip_prefix('-').unwrap_or(text);
    let ok = !digits.is_empty() && digits.len() <= 10 && digits.bytes().all(|b| b.is_ascii_digit());
    ok.then(|| text.parse().ok()).flatten()
}

/// A decimal number such as `-0.25` or `3`: digits, at most one dot, no exponent.
fn decimal(text: &str) -> Option<f64> {
    let body = text.strip_prefix('-').unwrap_or(text);
    let (whole, part) = body.split_once('.').unwrap_or((body, ""));
    let digits = |s: &str| s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || !digits(whole) || !digits(part) {
        return None;
    }
    let scale = (0..part.len()).fold(1.0, |s, _| s * 10.0);
    let value = whole.parse::<u32>().ok()? as f64 + part.parse::<u32>().unwrap_or(0) as f64 / scale;
    Some(if text.starts_with('-') { -value } else { value })
}

/// `#rrggbb` in lower case.
fn color(text: &str) -> Option<String> {
    let hex = text.strip_prefix('#')?;
    let ok = hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit());
    ok.then(|| text.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(lines: &[(&str, &str)]) -> Vec<(usize, String, String)> {
        lines
            .iter()
            .enumerate()
            .map(|(i, (name, value))| (i + 10, name.to_string(), value.to_string()))
            .collect()
    }

    fn setting(kind: &[(&str, &str)]) -> Setting {
        let mut lines = kind.to_vec();
        lines.extend([("label", "A label"), ("description", "What it does.")]);
        build("key", &section(&lines)).unwrap()
    }

    #[test]
    fn every_type_is_declared_with_its_default_and_limits() {
        assert_eq!(
            setting(&[("type", "bool"), ("default", "true")]).kind,
            Kind::Bool(true)
        );
        assert_eq!(
            setting(&[
                ("type", "int"),
                ("default", "3"),
                ("min", "1"),
                ("max", "10")
            ])
            .kind,
            Kind::Int {
                default: 3,
                min: 1,
                max: 10
            }
        );
        assert_eq!(
            setting(&[
                ("type", "float"),
                ("default", "0.5"),
                ("min", "0"),
                ("max", "1")
            ])
            .kind,
            Kind::Float {
                default: 0.5,
                min: 0.0,
                max: 1.0
            }
        );
        let text = setting(&[("type", "text"), ("default", "hello"), ("max_length", "40")]);
        assert_eq!(
            text.kind,
            Kind::Text {
                default: "hello".into(),
                max_length: 40
            }
        );
        assert_eq!(text.label, "A label");
        assert_eq!(
            setting(&[("type", "color"), ("default", "#E8743B")]).kind,
            Kind::Color("#e8743b".into())
        );
        let choice = setting(&[
            ("type", "choice"),
            ("default", "12h"),
            ("options", "24h, 12h"),
        ]);
        assert_eq!(
            choice.kind,
            Kind::Choice {
                default: "12h".into(),
                options: vec!["24h".into(), "12h".into()]
            }
        );
    }

    #[test]
    fn a_bad_declaration_names_the_line_and_the_rule() {
        let errors = |lines: &[(&str, &str)]| build("key", &section(lines)).unwrap_err();
        let full = |extra: &[(&str, &str)]| {
            let mut lines = extra.to_vec();
            lines.extend([("label", "L"), ("description", "D")]);
            errors(&lines)
        };
        assert!(errors(&[("type", "bool")])
            .iter()
            .any(|(_, m)| m.contains("needs `default`")));
        assert_eq!(full(&[("type", "list"), ("default", "x")])[0].0, 10);
        assert!(
            full(&[("type", "int"), ("default", "11"), ("max", "10")])[0]
                .1
                .contains("within")
        );
        assert!(
            full(&[("type", "choice"), ("default", "c"), ("options", "a, b")])[0]
                .1
                .contains("one of")
        );
        assert!(full(&[("type", "color"), ("default", "red")])[0]
            .1
            .contains("colour"));
        assert!(
            full(&[("type", "bool"), ("default", "true"), ("colour", "x")])[0]
                .1
                .contains("unknown key `colour`")
        );
    }

    #[test]
    fn the_users_text_becomes_a_value_or_the_default_with_a_reason() {
        let level = setting(&[
            ("type", "int"),
            ("default", "3"),
            ("min", "1"),
            ("max", "10"),
        ]);
        assert_eq!(level.read(None), (Value::Number(3.0), None));
        assert_eq!(level.read(Some("7")), (Value::Number(7.0), None));
        let (value, why) = level.read(Some("70"));
        assert_eq!(value, Value::Number(3.0));
        assert!(why.unwrap().contains("`70` does not fit"));
        let ratio = setting(&[("type", "float"), ("default", "0.5")]);
        assert_eq!(ratio.read(Some("-0.25")).0, Value::Number(-0.25));
        assert!(ratio.read(Some("1e9")).1.is_some());
        let mode = setting(&[("type", "choice"), ("default", "a"), ("options", "a,b")]);
        assert_eq!(mode.read(Some("b")).0, Value::Str("b".into()));
        assert!(mode.read(Some("c")).1.is_some());
        let on = setting(&[("type", "bool"), ("default", "false")]);
        assert_eq!(on.read(Some("true")).0, Value::Bool(true));
        let tint = setting(&[("type", "color"), ("default", "#000000")]);
        assert_eq!(tint.read(Some("#FFAA00")).0, Value::Str("#ffaa00".into()));
    }

    #[test]
    fn keys_are_lower_case_identifiers() {
        assert!(valid_key("show_seconds") && valid_key("a1"));
        assert!(!valid_key("") && !valid_key("1a") && !valid_key("Show") && !valid_key("a-b"));
        assert!(!valid_key(&"a".repeat(33)));
    }
}
