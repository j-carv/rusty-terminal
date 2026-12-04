//! The settings schema and `config.rs` must agree: every key, default, range and option.

use rterm::core::config::{self, Config, KeyChord, KeyName, Severity};
use rterm::core::settings::chords::{action_name, chord_text, parse_chord};
use rterm::core::settings::ini::IniDoc;
use rterm::core::settings::presets::PRESETS;
use rterm::core::settings::schema::{Kind, Setting, SETTINGS};
use rterm::core::settings::Store;

const EXAMPLE: &str = include_str!("../config.example.ini");

/// An INI file holding every default of the schema.
fn defaults_ini() -> String {
    let mut sections: Vec<(&str, Vec<String>)> = Vec::new();
    for s in SETTINGS {
        let line = match s.action() {
            Some(action) => s
                .default
                .split_whitespace()
                .map(|chord| format!("{chord} = {action}"))
                .collect::<Vec<_>>()
                .join("\n"),
            None => format!("{} = {}", s.key, s.literal(s.default)),
        };
        if line.is_empty() {
            continue;
        }
        match sections.iter_mut().find(|(name, _)| *name == s.section) {
            Some((_, lines)) => lines.push(line),
            None => sections.push((s.section, vec![line])),
        }
    }
    let mut out = String::new();
    for (name, lines) in sections {
        out.push_str(&format!("[{name}]\n{}\n", lines.join("\n")));
    }
    out
}

fn parse_clean(text: &str) -> Config {
    let (cfg, diags) = config::parse_report(text);
    assert!(diags.is_empty(), "diagnostics for\n{text}\n{diags:?}");
    cfg
}

fn diagnostics(text: &str) -> Vec<config::ConfigError> {
    config::parse_report(text).1
}

#[test]
fn schema_defaults_parse_without_warnings_and_equal_config_default() {
    assert_eq!(parse_clean(&defaults_ini()), Config::default());
}

#[test]
fn every_key_of_the_example_file_is_in_the_schema_and_vice_versa() {
    let doc = IniDoc::parse(EXAMPLE);
    let mut seen: Vec<(String, String)> = Vec::new();
    for section in doc.sections() {
        for entry in doc.entries(&section) {
            seen.push((section.clone(), entry.key.clone()));
            if section == "keys" {
                let action = entry.plain();
                assert!(
                    SETTINGS.iter().any(|s| s.action() == Some(action.as_str())
                        && parse_chord(&entry.key)
                            .is_some_and(|c| s.default_chords().contains(&c))),
                    "binding {} = {action} is not in the schema",
                    entry.key
                );
            } else {
                let setting = Setting::find(&section, &entry.key)
                    .unwrap_or_else(|| panic!("[{section}] {} is not in the schema", entry.key));
                assert_eq!(
                    setting.validate(&entry.plain()).as_deref(),
                    Ok(setting.default),
                    "[{section}] {} differs from the schema default",
                    entry.key
                );
            }
        }
    }
    for s in SETTINGS.iter().filter(|s| !s.is_chord()) {
        assert!(
            seen.contains(&(s.section.to_string(), s.key.to_string())),
            "[{}] {} is missing from config.example.ini",
            s.section,
            s.key
        );
    }
    for s in SETTINGS.iter().filter(|s| s.is_chord()) {
        for chord in s.default.split_whitespace() {
            assert!(
                seen.iter()
                    .any(|(sec, key)| sec == "keys" && parse_chord(key) == parse_chord(chord)),
                "default chord {chord} is missing from config.example.ini"
            );
        }
    }
}

#[test]
fn every_default_validates_to_itself() {
    for s in SETTINGS.iter().filter(|s| !s.is_chord()) {
        assert_eq!(
            s.validate(s.default).as_deref(),
            Ok(s.default),
            "{}",
            s.label
        );
    }
    for s in SETTINGS.iter().filter(|s| s.is_chord()) {
        for text in s.default.split_whitespace() {
            let chord = parse_chord(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(chord_text(&chord), text);
        }
    }
}

#[test]
fn default_key_bindings_match_config_exactly() {
    let from_schema: Vec<(KeyChord, String)> = SETTINGS
        .iter()
        .flat_map(|s| {
            let action = s.action().unwrap_or_default().to_string();
            s.default_chords()
                .into_iter()
                .map(move |c| (c, action.clone()))
        })
        .collect();
    let defaults = Config::default().keys;
    assert_eq!(from_schema.len(), defaults.len());
    for (chord, action) in from_schema {
        let bound = defaults.get(&chord).copied().map(action_name);
        assert_eq!(bound.as_deref(), Some(action.as_str()), "{chord:?}");
    }
}

#[test]
fn every_schema_action_is_accepted_by_config() {
    for s in SETTINGS.iter().filter(|s| s.is_chord()) {
        let action = s.action().unwrap();
        let cfg = parse_clean(&format!("[keys]\nf24 = {action}\n"));
        let f24 = parse_chord("f24").unwrap();
        let bound = cfg.keys.get(&f24).copied().map(action_name);
        assert_eq!(bound.as_deref(), Some(action), "{action}");
    }
}

#[test]
fn chord_spellings_are_read_like_config_reads_them() {
    let mut keys: Vec<String> = [
        "up", "down", "left", "right", "tab", "enter", "escape", "esc",
    ]
    .iter()
    .chain(&[
        "space",
        "backspace",
        "home",
        "end",
        "pageup",
        "pagedown",
        "insert",
    ])
    .chain(&[
        "delete", "plus", "minus", "comma", "period", "a", "z", "0", "9",
    ])
    .map(|k| k.to_string())
    .collect();
    keys.extend((1..=24).map(|n| format!("f{n}")));
    for key in &keys {
        for prefix in ["", "ctrl+", "alt+shift+", "ctrl+alt+shift+", "Shift+CTRL+"] {
            let text = format!("{prefix}{key}");
            let mine = parse_chord(&text).unwrap_or_else(|| panic!("{text}"));
            let cfg = parse_clean(&format!("[keys]\n{text} = scroll_to_top\n{text} = copy\n"));
            let bound = cfg.keys.get(&mine).copied().map(action_name);
            assert_eq!(bound.as_deref(), Some("copy"), "{text}");
            assert_eq!(parse_chord(&chord_text(&mine)), Some(mine), "{text}");
        }
    }
    for bad in ["ctrl+", "ctrl+ctrl+a", "super+a", "f25", "ab"] {
        assert!(parse_chord(bad).is_none(), "{bad}");
        let errors = diagnostics(&format!("[keys]\n{bad} = copy\n"));
        assert!(
            errors.iter().any(|e| e.severity == Severity::Error),
            "config accepts {bad}"
        );
    }
    assert_eq!(
        parse_chord("a"),
        Some(KeyChord {
            ctrl: false,
            alt: false,
            shift: false,
            key: KeyName::Char('a')
        })
    );
}

fn accepted(setting: &Setting, value: &str) -> bool {
    let text = format!("[{}]\n{} = {value}\n", setting.section, setting.key);
    !diagnostics(&text)
        .iter()
        .any(|d| d.severity == Severity::Error)
}

#[test]
fn ranges_and_options_are_the_ones_config_accepts() {
    for s in SETTINGS.iter().filter(|s| !s.is_chord()) {
        match s.kind {
            Kind::Int { min, max, .. } => {
                for ok in [min, max] {
                    assert!(accepted(s, &ok.to_string()), "{} {ok}", s.label);
                    assert!(s.validate(&ok.to_string()).is_ok(), "{} {ok}", s.label);
                }
                for bad in [min - 1, max + 1] {
                    assert!(!accepted(s, &bad.to_string()), "{} {bad}", s.label);
                    assert!(s.validate(&bad.to_string()).is_err(), "{} {bad}", s.label);
                }
            }
            Kind::Float { min, max, .. } => {
                for ok in [min, max] {
                    let text = ok.to_string();
                    assert!(accepted(s, &text), "{} {text}", s.label);
                    assert!(s.validate(&text).is_ok(), "{} {text}", s.label);
                }
                for bad in [min - 0.5, max + 0.5] {
                    let text = bad.to_string();
                    assert!(!accepted(s, &text), "{} {text}", s.label);
                    assert!(s.validate(&text).is_err(), "{} {text}", s.label);
                }
            }
            Kind::Choice(options) => {
                for (value, _) in options {
                    assert!(accepted(s, value), "{} {value}", s.label);
                }
                assert!(!accepted(s, "wavy"));
            }
            Kind::Bool => {
                assert!(accepted(s, "true") && accepted(s, "false"));
                assert!(!accepted(s, "maybe"));
            }
            Kind::Color => {
                assert!(accepted(s, "#a1b2c3"));
                assert!(!accepted(s, "#a1b2c"));
            }
            Kind::Theme | Kind::Font | Kind::Text => {
                assert!(accepted(s, &s.literal("x y")), "{}", s.label);
            }
            Kind::Chord { .. } => unreachable!(),
        }
    }
}

#[test]
fn shipped_presets_load_cleanly_through_the_store() {
    for preset in PRESETS {
        let mut store = Store::new("");
        store.apply_theme(preset.name);
        assert!(
            store.problems().is_empty(),
            "{}: {:?}",
            preset.name,
            store.problems()
        );
        let colors = &store.config().colors;
        assert_eq!(colors.theme, preset.name);
        assert_eq!(colors.background, preset.background, "{}", preset.name);
        assert_eq!(colors.foreground, preset.foreground, "{}", preset.name);
        assert_eq!(colors.cursor, preset.cursor, "{}", preset.name);
        assert_eq!(colors.selection, preset.selection, "{}", preset.name);
        assert_eq!(colors.palette, preset.ansi, "{}", preset.name);
    }
}

#[test]
fn the_example_file_round_trips_through_the_store_untouched() {
    let store = Store::new(EXAMPLE);
    assert_eq!(store.text(), EXAMPLE);
    assert!(!store.is_dirty());
    assert!(store.problems().is_empty(), "{:?}", store.problems());
    for s in SETTINGS {
        assert!(
            !store.is_modified(s),
            "{} should match the defaults",
            s.label
        );
    }
}

#[test]
fn editing_the_example_keeps_every_comment() {
    let mut store = Store::new(EXAMPLE);
    let size = Setting::find("font", "size").unwrap();
    store.set(size, "14").unwrap();
    store.bind("new_tab", parse_chord("ctrl+t").unwrap());
    let after = store.text();
    let comments = |t: &str| t.lines().filter(|l| l.starts_with('#')).count();
    assert_eq!(comments(&after), comments(EXAMPLE));
    assert!(after.contains("size = 14"));
    assert!(store.problems().is_empty(), "{:?}", store.problems());
}

/// Every section and key `config.rs` has, found through the `Debug` form of `Config::default()`:
/// a new field there fails this test until the schema (and the example file) know it.
#[test]
fn every_section_and_key_of_config_is_in_the_schema() {
    let dump = format!("{:#?}", Config::default());
    let mut section = String::new();
    let mut seen = 0;
    for line in dump.lines().skip(1) {
        let indent = line.len() - line.trim_start().len();
        let Some((name, _)) = line.trim().split_once(": ") else {
            continue;
        };
        match indent {
            // `[profile.<name>]` sections are free-form, like `[themes.<name>]`: the user names
            // them, so there is no fixed key for the schema to list (see the test below). The
            // same goes for `[mods.<name>]`: its keys are the settings that mod declares.
            4 if name == "profiles" || name == "mod_settings" => section = String::new(),
            4 => {
                assert!(
                    SETTINGS.iter().any(|s| s.section == name),
                    "config.rs has a section `{name}` the schema does not know"
                );
                section = name.to_string();
            }
            8 if section == "keys" => {}
            8 if section == "colors" && name == "palette" => {
                assert!((0..16).all(|i| Setting::find("colors", &format!("palette{i}")).is_some()));
            }
            8 => {
                seen += 1;
                assert!(
                    Setting::find(&section, name).is_some(),
                    "config.rs has the key [{section}] {name} the schema does not know"
                );
            }
            _ => {}
        }
    }
    assert!(seen > 20, "the Debug walk found only {seen} keys");
}

/// Profiles have no schema rows (their names are the user's), so the one thing to guarantee is that
/// the settings tool leaves them alone: no problems reported, text untouched around an edit.
#[test]
fn profile_sections_are_left_alone_by_the_settings_store() {
    let text = "[profile.PowerShell 7]\ncommand = \"pwsh.exe\"\ncwd = \"C:\\\\dev\"\n\n[shell]\nprogram = \"auto\"\n";
    let mut store = Store::new(text);
    assert!(store.problems().is_empty(), "{:?}", store.problems());
    assert_eq!(store.config().profiles.len(), 1);
    let unix_tools = Setting::find("shell", "unix_tools").unwrap();
    store.set(unix_tools, "false").unwrap();
    let after = store.text();
    assert!(
        after.starts_with("[profile.PowerShell 7]\ncommand = \"pwsh.exe\"\ncwd = \"C:\\\\dev\"\n")
    );
    assert!(after.contains("unix_tools = false"));
    assert!(store.problems().is_empty(), "{:?}", store.problems());
    assert_eq!(store.config().profiles.len(), 1);
}
