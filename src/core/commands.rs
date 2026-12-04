//! The command palette's list: every thing the user can run by name, so nothing has to be
//! remembered. The tabs to go to, the profiles to open and the key-binding actions, each with
//! the key bound to it.
//!
//! The list is built here from the state of the place it opens in and handed to the palette
//! (drawn by the settings library, see `docs/MODAL-UI.md`) as text, one row per line:
//! `group<TAB>text<TAB>key`. The palette answers with the place of the row picked, and
//! [`Row::command`] is what runs.

use crate::core::config::{parse_action, Action, KeyMap};
use crate::core::menu::{key_label, Command};

/// The actions offered, by their `[keys]` names, in the order shown. The numbered ones
/// (`select_tab_3`, `new_tab_profile_2`) are not here: the tab and profile rows stand for them.
pub const ACTIONS: &[&str] = &[
    "new_tab",
    "close_tab",
    "next_tab",
    "prev_tab",
    "move_tab_left",
    "move_tab_right",
    "split_vertical",
    "split_horizontal",
    "close_pane",
    "toggle_zoom_pane",
    "focus_left",
    "focus_right",
    "focus_up",
    "focus_down",
    "copy",
    "paste",
    "search",
    "select_last_output",
    "copy_last_output",
    "scroll_to_prev_prompt",
    "scroll_to_next_prompt",
    "scroll_to_top",
    "scroll_to_bottom",
    "font_increase",
    "font_decrease",
    "font_reset",
    "open_settings",
    "toggle_quake",
];

/// Group names of the rows, as the palette receives them.
pub const GROUP_TAB: &str = "tab";
pub const GROUP_PROFILE: &str = "profile";
pub const GROUP_ACTION: &str = "action";
pub const GROUP_MOD: &str = "mod";

/// One row of the palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// [`GROUP_TAB`], [`GROUP_PROFILE`], [`GROUP_MOD`] or [`GROUP_ACTION`].
    pub group: &'static str,
    /// A tab's title, a profile's name or an action's `[keys]` name.
    pub text: String,
    /// The key bound to it; may be empty.
    pub key: String,
    /// What picking it does.
    pub command: Command,
}

/// The rows for a place with these tabs (their titles; `active` is the one in front), the
/// profiles of the "+" menu and the `extras` found besides them (shells, `ssh` hosts), and the
/// entries the `mods` added ("mod: title"). The other tabs come first, then what can be
/// opened, then the mods' entries, then the actions.
pub fn rows(
    tabs: &[String],
    active: usize,
    (profiles, extras): (&[String], &[String]),
    mods: &[String],
    keys: &KeyMap,
) -> Vec<Row> {
    let mut out = Vec::new();
    for (i, title) in tabs.iter().enumerate().filter(|(i, _)| *i != active) {
        let n = (i + 1).min(255) as u8;
        out.push(Row {
            group: GROUP_TAB,
            text: title.clone(),
            key: numbered_key(n, Action::SelectTab(n), keys),
            command: Command::SelectTab(i),
        });
    }
    for (i, name) in profiles.iter().enumerate() {
        let n = (i + 1).min(255) as u8;
        out.push(Row {
            group: GROUP_PROFILE,
            text: name.clone(),
            key: numbered_key(n, Action::NewTabProfile(n), keys),
            command: Command::Profile(n),
        });
    }
    for (i, name) in extras.iter().enumerate() {
        out.push(Row {
            group: GROUP_PROFILE,
            text: name.clone(),
            key: String::new(),
            command: Command::Launch(i),
        });
    }
    out.push(Row {
        group: GROUP_PROFILE,
        text: super::menu::EDIT_PROFILES.to_string(),
        key: String::new(),
        command: Command::EditProfiles,
    });
    for (i, text) in mods.iter().enumerate() {
        out.push(Row {
            group: GROUP_MOD,
            text: text.clone(),
            key: String::new(),
            command: Command::Mod(i),
        });
    }
    for name in ACTIONS {
        if let Ok(action) = parse_action(name) {
            out.push(Row {
                group: GROUP_ACTION,
                text: (*name).to_string(),
                key: key_label(action, keys),
                command: Command::Run(action),
            });
        }
    }
    out
}

/// The key of a numbered action; only the first nine have one.
fn numbered_key(n: u8, action: Action, keys: &KeyMap) -> String {
    if (1..=9).contains(&n) {
        key_label(action, keys)
    } else {
        String::new()
    }
}

/// A field of a row as it travels: one line, no tabs.
fn field(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// The text handed to the palette: `light` or `dark` on the first line, then one row per line.
pub fn encode(rows: &[Row], light: bool) -> String {
    let mut out = String::from(if light { "light\n" } else { "dark\n" });
    for row in rows {
        out.push_str(row.group);
        out.push('\t');
        out.push_str(&field(&row.text));
        out.push('\t');
        out.push_str(&field(&row.key));
        out.push('\n');
    }
    out
}

/// What [`encode`] wrote: whether the theme is light, and `(group, text, key)` of each row.
pub fn decode(text: &str) -> (bool, Vec<(String, String, String)>) {
    let mut lines = text.lines();
    let light = lines.next() == Some("light");
    let rows = lines
        .map(|line| {
            let mut parts = line.splitn(3, '\t').map(str::to_string);
            let mut next = || parts.next().unwrap_or_default();
            (next(), next(), next())
        })
        .collect();
    (light, rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::Config;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn every_listed_action_exists() {
        for name in ACTIONS {
            assert!(parse_action(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn the_other_tabs_come_first_then_the_profiles_then_the_actions() {
        let keys = Config::default().keys;
        let list = rows(
            &names(&["a", "b", "c"]),
            1,
            (&names(&["pwsh"]), &names(&["ssh vps"])),
            &[],
            &keys,
        );
        let head: Vec<(&str, &str)> = list[..6].iter().map(|r| (r.group, &r.text[..])).collect();
        assert_eq!(
            head,
            [
                (GROUP_TAB, "a"),
                (GROUP_TAB, "c"),
                (GROUP_PROFILE, "pwsh"),
                (GROUP_PROFILE, "ssh vps"),
                (GROUP_PROFILE, "Edit profiles..."),
                (GROUP_ACTION, "new_tab")
            ]
        );
        assert_eq!(list[1].command, Command::SelectTab(2));
        assert_eq!(list[2].command, Command::Profile(1));
        assert_eq!(list[3].command, Command::Launch(0));
        assert_eq!(list[3].key, "", "only the numbered profiles have a key");
        assert_eq!(list[4].command, Command::EditProfiles);
        assert_eq!(list.len(), 5 + ACTIONS.len());
    }

    #[test]
    fn the_entries_of_the_mods_come_before_the_actions() {
        let keys = Config::default().keys;
        let mods = names(&["clock: Toggle seconds", "notes: New note"]);
        let list = rows(&[], 0, (&[], &[]), &mods, &keys);
        let at = list.iter().position(|r| r.group == GROUP_MOD).unwrap();
        assert_eq!(list[at].text, "clock: Toggle seconds");
        assert_eq!(list[at].command, Command::Mod(0));
        assert_eq!(list[at + 1].command, Command::Mod(1));
        assert_eq!(list[at + 2].group, GROUP_ACTION);
        assert_eq!(list.len(), 1 + 2 + ACTIONS.len());
    }

    #[test]
    fn a_row_carries_the_key_bound_to_it() {
        let keys = Config::default().keys;
        let list = rows(&[], 0, (&[], &[]), &[], &keys);
        let key = |name: &str| list.iter().find(|r| r.text == name).unwrap().key.clone();
        assert_eq!(key("copy"), "Ctrl+Shift+C");
        assert_eq!(key("close_tab"), "", "not bound by default");
    }

    #[test]
    fn the_text_goes_and_comes_back_with_tabs_and_line_ends_made_spaces() {
        let keys = Config::default().keys;
        let list = rows(&names(&["x", "odd\ttitle\n"]), 0, (&[], &[]), &[], &keys);
        let (light, back) = decode(&encode(&list, true));
        assert!(light);
        assert_eq!(back.len(), list.len());
        assert_eq!(
            back[0],
            ("tab".into(), "odd title ".into(), back[0].2.clone())
        );
        let (light, back) = decode(&encode(&[], false));
        assert!(!light && back.is_empty());
    }
}
