//! The working copy of the config file: edits go into an [`IniDoc`] (keeping comments and
//! order), and values are read back through `config.rs` so the TUI shows exactly what the
//! terminal will use.

use super::chords::{action_name, chord_text, parse_chord};
use super::ini::{unquote, IniDoc};
use super::presets::{self, EMBEDDED};
use super::schema::{hex, Category, Kind, Setting, SETTINGS};
use crate::core::config::{self, Colors, Config, ConfigError, KeyChord, Rgb, Severity};

/// A theme as shown in the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeEntry {
    /// Name used in the file.
    pub name: String,
    /// Name shown to the user.
    pub label: String,
    /// Defined by the user in a `[themes.<name>]` section the picker does not ship.
    pub custom: bool,
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Rgb,
    pub selection: Rgb,
    pub ansi: [Rgb; 16],
}

/// One `[profile.<name>]` section as the editor shows it. An empty field is a key the file
/// does not have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProfileEntry {
    pub name: String,
    pub command: String,
    pub cwd: String,
    pub title: String,
    pub icon: String,
    pub theme: String,
}

impl ProfileEntry {
    /// The keys of the section with their values, in the order they are written.
    fn fields(&self) -> [(&'static str, &str); 5] {
        [
            ("command", &self.command),
            ("cwd", &self.cwd),
            ("title", &self.title),
            ("icon", &self.icon),
            ("theme", &self.theme),
        ]
    }
}

/// The file being edited.
pub struct Store {
    doc: IniDoc,
    /// The text last read from or written to disk.
    saved: String,
    /// The working text, resolved by `config.rs`.
    cfg: Config,
    /// Colours of the active theme without the direct `[colors]` overrides.
    base: Colors,
    problems: Vec<ConfigError>,
}

/// The colour a `[colors]` key names.
fn color_of(colors: &Colors, key: &str) -> Option<Rgb> {
    match key {
        "foreground" => Some(colors.foreground),
        "background" => Some(colors.background),
        "cursor" => Some(colors.cursor),
        "selection" => Some(colors.selection),
        _ => {
            let index: usize = key.strip_prefix("palette")?.parse().ok()?;
            colors.palette.get(index).copied()
        }
    }
}

/// Every key of `[colors]` that overrides the theme.
fn color_keys() -> Vec<String> {
    let mut keys: Vec<String> = ["foreground", "background", "cursor", "selection"]
        .iter()
        .map(|k| k.to_string())
        .collect();
    keys.extend((0..16).map(|i| format!("palette{i}")));
    keys
}

impl Store {
    /// Opens `text` (the file content; empty for a file that does not exist yet).
    pub fn new(text: &str) -> Store {
        let doc = IniDoc::parse(text);
        let mut store = Store {
            saved: doc.text(),
            doc,
            cfg: Config::default(),
            base: Colors::default(),
            problems: Vec::new(),
        };
        store.refresh();
        store
    }

    fn refresh(&mut self) {
        let (cfg, problems) = config::parse_report(&self.doc.text());
        self.cfg = cfg;
        self.problems = problems;
        self.base = self.theme_colors(&self.cfg.colors.theme.clone());
    }

    /// The colours of theme `name`, ignoring the direct `[colors]` overrides.
    fn theme_colors(&self, name: &str) -> Colors {
        let mut doc = self.doc.clone();
        for key in color_keys() {
            doc.unset("colors", &key);
        }
        doc.set("colors", "theme", &super::schema::quote(name));
        config::parse_report(&doc.text()).0.colors
    }

    /// The working text.
    pub fn text(&self) -> String {
        self.doc.text()
    }

    /// True when the working text differs from what is on disk.
    pub fn is_dirty(&self) -> bool {
        self.doc.text() != self.saved
    }

    /// Records that the working text is now on disk.
    pub fn mark_saved(&mut self) {
        self.saved = self.doc.text();
    }

    /// The working text as the terminal will read it.
    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// Errors and warnings `config.rs` finds in the working text.
    pub fn problems(&self) -> &[ConfigError] {
        &self.problems
    }

    /// The first error (the terminal rejects the whole file because of it), if any.
    pub fn first_error(&self) -> Option<&ConfigError> {
        self.problems.iter().find(|p| p.severity == Severity::Error)
    }

    /// The effective value of a setting as plain text. Key bindings answer with their first
    /// chord (empty when unbound); use [`Store::bindings`] for all of them.
    pub fn plain(&self, setting: &Setting) -> String {
        match setting.kind {
            Kind::Chord { action } => self
                .bindings(action)
                .first()
                .map(chord_text)
                .unwrap_or_default(),
            Kind::Theme => self.cfg.colors.theme.clone(),
            Kind::Color => color_of(&self.cfg.colors, setting.key)
                .map(hex)
                .unwrap_or_else(|| setting.default.to_string()),
            _ => self
                .doc
                .get(setting.section, setting.key)
                .and_then(|raw| setting.validate(&unquote(&raw)).ok())
                .unwrap_or_else(|| setting.default.to_string()),
        }
    }

    /// True when the value differs from what the default would give: the default value for
    /// most settings, the theme's colour for colours, the default chord for bindings.
    pub fn is_modified(&self, setting: &Setting) -> bool {
        match setting.kind {
            Kind::Chord { action } => {
                let mut have = self.bindings(action);
                let mut want = setting.default_chords();
                have.sort();
                want.sort();
                have != want
            }
            Kind::Color => {
                let base = color_of(&self.base, setting.key).map(hex);
                Some(self.plain(setting)) != base
            }
            _ => self.plain(setting) != setting.default,
        }
    }

    /// How many settings of `category` are modified.
    pub fn modified_count(&self, category: Category) -> usize {
        category.settings().filter(|s| self.is_modified(s)).count()
    }

    /// Validates and writes `input` for a setting. Key bindings use [`Store::bind`].
    pub fn set(&mut self, setting: &Setting, input: &str) -> Result<(), String> {
        if setting.is_chord() {
            return Err("use the shortcut editor".into());
        }
        let plain = setting.validate(input)?;
        self.doc
            .set(setting.section, setting.key, &setting.literal(&plain));
        self.refresh();
        Ok(())
    }

    /// Restores the default: removes the key from the file (key bindings go back to the default
    /// chord).
    pub fn reset(&mut self, setting: &Setting) {
        match setting.action() {
            Some(action) => self.reset_binding(action, &setting.default_chords()),
            None => {
                self.doc.unset(setting.section, setting.key);
                self.refresh();
            }
        }
    }

    // ----- profiles -----------------------------------------------------------------------

    /// Every `[profile.<name>]` section, in file order (one without a command included, so it
    /// can be completed).
    pub fn profiles(&self) -> Vec<ProfileEntry> {
        let value = |section: &str, key: &str| {
            self.doc
                .get(section, key)
                .map(|raw| unquote(&raw))
                .unwrap_or_default()
        };
        self.doc
            .sections()
            .iter()
            .filter_map(|section| {
                let name = section.strip_prefix("profile.")?;
                Some(ProfileEntry {
                    name: name.to_string(),
                    command: value(section, "command"),
                    cwd: value(section, "cwd"),
                    title: value(section, "title"),
                    icon: value(section, "icon"),
                    theme: value(section, "theme"),
                })
            })
            .collect()
    }

    /// Writes `profile`: over the section of `original` (renamed when the name changed), or as
    /// a new section at the end of the file. Empty fields leave the file.
    pub fn save_profile(
        &mut self,
        original: Option<&str>,
        profile: &ProfileEntry,
    ) -> Result<(), String> {
        let name = profile.name.trim();
        if name.is_empty() {
            return Err("Give the profile a name".into());
        }
        if name.contains(['[', ']', '\n', '\r']) {
            return Err("The name cannot have [ or ]".into());
        }
        if profile.command.trim().is_empty() {
            return Err("The command is what the profile runs: it cannot be empty".into());
        }
        let taken = self.profiles().iter().any(|p| p.name == name);
        if taken && original != Some(name) {
            return Err(format!("There is already a profile named {name}"));
        }
        let section = format!("profile.{name}");
        if let Some(old) = original.filter(|old| *old != name) {
            self.doc.rename_section(&format!("profile.{old}"), &section);
        }
        for (key, value) in profile.fields() {
            if value.trim().is_empty() {
                self.doc.unset(&section, key);
            } else {
                self.doc
                    .set(&section, key, &super::schema::quote(value.trim()));
            }
        }
        self.refresh();
        Ok(())
    }

    /// Removes the section of profile `name`.
    pub fn delete_profile(&mut self, name: &str) {
        self.doc.remove_section(&format!("profile.{name}"));
        self.refresh();
    }

    // ----- themes -------------------------------------------------------------------------

    /// Every theme the picker shows: the shipped ones, then the user's own `[themes.*]`.
    pub fn themes(&self) -> Vec<ThemeEntry> {
        let sections = self.doc.sections();
        let defined = |name: &str| sections.iter().any(|s| s == &format!("themes.{name}"));
        let mut out: Vec<ThemeEntry> = presets::PRESETS
            .iter()
            .map(|p| {
                if defined(p.name) {
                    self.entry(p.name, p.label, false)
                } else {
                    ThemeEntry {
                        name: p.name.into(),
                        label: p.label.into(),
                        custom: false,
                        background: p.background,
                        foreground: p.foreground,
                        cursor: p.cursor,
                        selection: p.selection,
                        ansi: p.ansi,
                    }
                }
            })
            .collect();
        for section in &sections {
            let Some(name) = section.strip_prefix("themes.") else {
                continue;
            };
            if presets::preset(name).is_none() && !out.iter().any(|t| t.name == name) {
                out.push(self.entry(name, name, true));
            }
        }
        out
    }

    fn entry(&self, name: &str, label: &str, custom: bool) -> ThemeEntry {
        let c = self.theme_colors(name);
        ThemeEntry {
            name: name.into(),
            label: label.into(),
            custom,
            background: c.background,
            foreground: c.foreground,
            cursor: c.cursor,
            selection: c.selection,
            ansi: c.palette,
        }
    }

    /// Selects theme `name`. A shipped theme the file does not define yet is written as a
    /// `[themes.<name>]` section first. Direct `[colors]` overrides are removed, since they
    /// would hide the theme.
    pub fn apply_theme(&mut self, name: &str) {
        let section = format!("themes.{name}");
        if !EMBEDDED.contains(&name) && !self.doc.has_section(&section) {
            if let Some(p) = presets::preset(name) {
                self.doc.set(&section, "foreground", &hex(p.foreground));
                self.doc.set(&section, "background", &hex(p.background));
                self.doc.set(&section, "cursor", &hex(p.cursor));
                self.doc.set(&section, "selection", &hex(p.selection));
                for (i, c) in p.ansi.iter().enumerate() {
                    self.doc.set(&section, &format!("palette{i}"), &hex(*c));
                }
            }
        }
        for key in color_keys() {
            self.doc.unset("colors", &key);
        }
        self.doc.set("colors", "theme", &super::schema::quote(name));
        self.refresh();
    }

    // ----- key bindings -------------------------------------------------------------------

    /// Chords currently bound to `action`, the default ones first and in their default order.
    pub fn bindings(&self, action: &str) -> Vec<KeyChord> {
        let defaults = SETTINGS
            .iter()
            .find(|s| s.action() == Some(action))
            .map(Setting::default_chords)
            .unwrap_or_default();
        let mut chords: Vec<KeyChord> = self
            .cfg
            .keys
            .iter()
            .filter(|(_, a)| action_name(**a) == action)
            .map(|(chord, _)| *chord)
            .collect();
        chords.sort_by_key(|c| {
            (
                defaults.iter().position(|d| d == c).unwrap_or(usize::MAX),
                *c,
            )
        });
        chords
    }

    /// The action `chord` is bound to.
    pub fn owner(&self, chord: &KeyChord) -> Option<String> {
        self.cfg.keys.get(chord).map(|a| action_name(*a))
    }

    /// Removes the `[keys]` lines that name `chord`, however they are spelled.
    fn drop_lines_for(&mut self, chord: &KeyChord) {
        let lines: Vec<usize> = self
            .doc
            .entries("keys")
            .into_iter()
            .filter(|e| parse_chord(&e.key) == Some(*chord))
            .map(|e| e.line)
            .collect();
        for line in lines.into_iter().rev() {
            self.doc.remove_line(line);
        }
    }

    /// Makes `chord` unbound: drops its lines, and writes `chord = none` if a default still
    /// binds it.
    fn forget_chord(&mut self, chord: &KeyChord) {
        self.drop_lines_for(chord);
        self.refresh();
        if self.cfg.keys.contains_key(chord) {
            self.doc.set("keys", &chord_text(chord), "none");
            self.refresh();
        }
    }

    /// Binds `chord` to `action` as its only chord. Whatever `chord` did before is replaced.
    pub fn bind(&mut self, action: &str, chord: KeyChord) {
        for old in self.bindings(action) {
            if old != chord {
                self.forget_chord(&old);
            }
        }
        self.drop_lines_for(&chord);
        self.refresh();
        if self.owner(&chord).as_deref() != Some(action) {
            self.doc.set("keys", &chord_text(&chord), action);
            self.refresh();
        }
    }

    /// Leaves `action` without any chord.
    pub fn unbind(&mut self, action: &str) {
        for chord in self.bindings(action) {
            self.forget_chord(&chord);
        }
    }

    /// Brings `action` back to its default chords (none when it has no default).
    fn reset_binding(&mut self, action: &str, defaults: &[KeyChord]) {
        let lines: Vec<usize> = self
            .doc
            .entries("keys")
            .into_iter()
            .filter(|e| e.plain() == action)
            .map(|e| e.line)
            .collect();
        for line in lines.into_iter().rev() {
            self.doc.remove_line(line);
        }
        for chord in defaults {
            self.drop_lines_for(chord);
        }
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::settings::schema::SETTINGS;

    #[test]
    fn profiles_are_listed_saved_renamed_and_deleted_in_place() {
        let mut store = Store::new("# mine\n[font]\nsize = 12\n");
        assert!(store.profiles().is_empty());
        let mut dev = ProfileEntry {
            name: "Dev".into(),
            command: "pwsh.exe -NoLogo".into(),
            cwd: "C:\\work".into(),
            ..ProfileEntry::default()
        };
        store.save_profile(None, &dev).unwrap();
        assert_eq!(
            store.text(),
            "# mine\n[font]\nsize = 12\n\n[profile.Dev]\ncommand = \"pwsh.exe -NoLogo\"\ncwd = \"C:\\\\work\"\n"
        );
        assert_eq!(store.profiles(), vec![dev.clone()]);
        assert_eq!(store.config().profiles[0].command, "pwsh.exe -NoLogo");

        // A new name renames the section; an emptied field leaves the file.
        dev.name = "Dev box".into();
        dev.cwd.clear();
        dev.title = "dev".into();
        store.save_profile(Some("Dev"), &dev).unwrap();
        assert_eq!(
            store.text(),
            "# mine\n[font]\nsize = 12\n\n[profile.Dev box]\ncommand = \"pwsh.exe -NoLogo\"\ntitle = \"dev\"\n"
        );

        store.delete_profile("Dev box");
        assert_eq!(store.text(), "# mine\n[font]\nsize = 12\n\n");
    }

    #[test]
    fn a_profile_needs_a_name_of_its_own_and_a_command() {
        let mut store = Store::new("[profile.A]\ncommand = \"cmd.exe\"\n");
        let before = store.text();
        let entry = |name: &str, command: &str| ProfileEntry {
            name: name.into(),
            command: command.into(),
            ..ProfileEntry::default()
        };
        assert!(store.save_profile(None, &entry(" ", "x")).is_err());
        assert!(store.save_profile(None, &entry("a]b", "x")).is_err());
        assert!(store.save_profile(None, &entry("B", " ")).is_err());
        assert!(store.save_profile(None, &entry("A", "x")).is_err());
        assert_eq!(store.text(), before);
        // Saving a profile over itself is not a clash.
        store
            .save_profile(Some("A"), &entry("A", "pwsh.exe"))
            .unwrap();
        assert_eq!(store.profiles()[0].command, "pwsh.exe");
    }

    fn setting(section: &str, key: &str) -> &'static Setting {
        Setting::find(section, key).unwrap()
    }

    fn chord(text: &str) -> KeyChord {
        parse_chord(text).unwrap()
    }

    fn binding(action: &str) -> &'static Setting {
        SETTINGS
            .iter()
            .find(|s| s.action() == Some(action))
            .unwrap()
    }

    #[test]
    fn empty_file_gives_defaults_and_nothing_modified() {
        let store = Store::new("");
        assert!(!store.is_dirty());
        for s in SETTINGS {
            assert!(!store.is_modified(s), "{}", s.label);
        }
        assert_eq!(store.plain(setting("font", "size")), "12");
        assert_eq!(store.plain(setting("colors", "background")), "#16181d");
    }

    #[test]
    fn set_writes_through_and_reads_back() {
        let mut store = Store::new("# hi\n[font]\nsize = 12\n");
        store.set(setting("font", "size"), "14,5").unwrap();
        assert_eq!(store.plain(setting("font", "size")), "14.5");
        assert!(store.is_modified(setting("font", "size")));
        assert!(store.is_dirty());
        assert_eq!(store.text(), "# hi\n[font]\nsize = 14.5\n");
        assert_eq!(store.config().font.size, 14.5);
        store.mark_saved();
        assert!(!store.is_dirty());
    }

    #[test]
    fn set_rejects_invalid_input_without_touching_the_file() {
        let mut store = Store::new("[window]\ncols = 100\n");
        let err = store.set(setting("window", "cols"), "5000").unwrap_err();
        assert!(err.contains("10 to 1000"), "{err}");
        assert!(store.set(setting("cursor", "style"), "wavy").is_err());
        assert!(store.set(setting("colors", "cursor"), "red").is_err());
        assert!(store.set(setting("shell", "program"), "  ").is_err());
        assert_eq!(store.text(), "[window]\ncols = 100\n");
    }

    #[test]
    fn text_values_are_quoted_and_escaped() {
        let mut store = Store::new("");
        let shell = setting("shell", "program");
        store.set(shell, "C:\\Program Files\\x \"y\".exe").unwrap();
        assert_eq!(
            store.text(),
            "[shell]\nprogram = \"C:\\\\Program Files\\\\x \\\"y\\\".exe\"\n"
        );
        assert_eq!(store.plain(shell), "C:\\Program Files\\x \"y\".exe");
        assert!(store.problems().is_empty());
    }

    #[test]
    fn reset_removes_the_key() {
        let mut store = Store::new("[cursor]\nblink = false\nstyle = bar\n");
        store.reset(setting("cursor", "blink"));
        assert_eq!(store.text(), "[cursor]\nstyle = bar\n");
        assert!(!store.is_modified(setting("cursor", "blink")));
        assert!(store.is_modified(setting("cursor", "style")));
    }

    #[test]
    fn invalid_values_in_the_file_show_the_default_and_are_reported() {
        let store = Store::new("[font]\nsize = 500\n");
        assert_eq!(store.plain(setting("font", "size")), "12");
        assert_eq!(store.first_error().unwrap().line, 2);
    }

    #[test]
    fn colour_overrides_are_modified_only_when_they_differ_from_the_theme() {
        let mut store = Store::new("");
        let fg = setting("colors", "foreground");
        store.set(fg, "#ff0000").unwrap();
        assert!(store.is_modified(fg));
        store.apply_theme("campbell");
        assert!(!store.is_modified(fg), "applying a theme drops overrides");
        assert_eq!(store.plain(fg), "#cccccc");
        assert!(!store.is_modified(setting("colors", "palette1")));
        assert!(store.is_modified(setting("colors", "theme")));
    }

    #[test]
    fn applying_a_shipped_theme_writes_its_section_once() {
        let mut store = Store::new("[font]\nsize = 12\n");
        store.apply_theme("dracula");
        let text = store.text();
        assert!(text.contains("[themes.dracula]\n"), "{text}");
        assert!(text.contains("[colors]\ntheme = \"dracula\"\n"), "{text}");
        assert!(store.problems().is_empty(), "{:?}", store.problems());
        assert_eq!(store.config().colors.background, Rgb::new(0x28, 0x2A, 0x36));
        store.apply_theme("nord");
        store.apply_theme("dracula");
        assert_eq!(store.text().matches("[themes.dracula]").count(), 1);
    }

    #[test]
    fn campbell_needs_no_section_and_unknown_names_just_set_the_theme() {
        let mut store = Store::new("");
        store.apply_theme("campbell");
        assert_eq!(store.text(), "[colors]\ntheme = \"campbell\"\n");
        let mut store = Store::new("[themes.noite]\nbackground = #101418\n");
        store.apply_theme("noite");
        assert_eq!(store.config().colors.background, Rgb::new(0x10, 0x14, 0x18));
        assert!(store.problems().is_empty());
    }

    #[test]
    fn themes_list_shipped_presets_then_custom_sections() {
        let store = Store::new("[themes.noite]\nbackground = #101418\n");
        let themes = store.themes();
        assert_eq!(themes[0].name, "rusty-dark");
        let last = themes.last().unwrap();
        assert_eq!(last.name, "noite");
        assert!(last.custom);
        assert_eq!(last.background, Rgb::new(0x10, 0x14, 0x18));
        assert_eq!(themes.len(), presets::PRESETS.len() + 1);
    }

    #[test]
    fn rebinding_a_default_chord_unbinds_the_old_one_with_none() {
        let mut store = Store::new("");
        let new_tab = binding("new_tab");
        assert_eq!(store.plain(new_tab), "ctrl+shift+t");
        store.bind("new_tab", chord("ctrl+t"));
        assert_eq!(store.bindings("new_tab"), [chord("ctrl+t")]);
        assert_eq!(store.owner(&chord("ctrl+shift+t")), None);
        assert_eq!(
            store.text(),
            "[keys]\nctrl+shift+t = none\nctrl+t = new_tab\n"
        );
        assert!(store.is_modified(new_tab));
        assert!(store.problems().is_empty());
    }

    #[test]
    fn binding_a_taken_chord_steals_it() {
        let mut store = Store::new("");
        store.bind("close_tab", chord("ctrl+shift+t"));
        assert_eq!(
            store.owner(&chord("ctrl+shift+t")).as_deref(),
            Some("close_tab")
        );
        assert!(store.bindings("new_tab").is_empty());
    }

    #[test]
    fn reset_binding_restores_the_default_chord_and_cleans_the_file() {
        let mut store = Store::new("");
        store.bind("new_tab", chord("ctrl+t"));
        store.reset(binding("new_tab"));
        assert_eq!(store.bindings("new_tab"), [chord("ctrl+shift+t")]);
        assert_eq!(store.text(), "[keys]\n");
        assert!(!store.is_modified(binding("new_tab")));
    }

    #[test]
    fn rebinding_to_the_default_chord_writes_nothing_extra() {
        let mut store = Store::new("[keys]\nctrl+t = new_tab\nctrl+shift+t = none\n");
        store.bind("new_tab", chord("ctrl+shift+t"));
        assert_eq!(store.text(), "[keys]\n");
    }

    #[test]
    fn chords_spelled_differently_in_the_file_are_found() {
        let mut store = Store::new("[keys]\nCtrl+Shift+T = close_tab\n");
        assert_eq!(
            store.owner(&chord("ctrl+shift+t")).as_deref(),
            Some("close_tab")
        );
        store.bind("new_tab", chord("ctrl+shift+t"));
        assert_eq!(store.text(), "[keys]\n");
    }

    #[test]
    fn unbind_leaves_the_action_without_chords() {
        let mut store = Store::new("");
        store.unbind("copy");
        assert!(store.bindings("copy").is_empty());
        assert_eq!(store.plain(binding("copy")), "");
        assert!(store.is_modified(binding("copy")));
        store.reset(binding("copy"));
        assert_eq!(
            store.bindings("copy"),
            [chord("ctrl+shift+c"), chord("ctrl+insert")]
        );
    }

    #[test]
    fn actions_without_a_default_start_unbound_and_bind_cleanly() {
        let mut store = Store::new("");
        let close_tab = binding("close_tab");
        assert!(store.bindings("close_tab").is_empty());
        assert!(!store.is_modified(close_tab));
        store.bind("close_tab", chord("ctrl+shift+q"));
        assert_eq!(store.text(), "[keys]\nctrl+shift+q = close_tab\n");
        store.reset(close_tab);
        assert_eq!(store.text(), "[keys]\n");
    }

    #[test]
    fn modified_count_counts_by_category() {
        let mut store = Store::new("");
        store.set(setting("cursor", "blink"), "false").unwrap();
        store.set(setting("font", "size"), "13").unwrap();
        assert_eq!(store.modified_count(Category::Cursor), 1);
        assert_eq!(store.modified_count(Category::Font), 1);
        assert_eq!(store.modified_count(Category::Keys), 0);
    }
}
