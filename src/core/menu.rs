//! The context menus: which entries each one has for the state under the pointer, and how big
//! each entry is drawn.
//!
//! Three menus share the model: the pane's (right click on the text, or the Menu key), a tab's
//! (right click on a tab of the strip) and the profile list of the "+" button. An entry carries
//! the [`Command`] it runs; the platform layer shows the entries, drawn with the theme, and
//! runs the command of the one picked. What changes with the state is which entries are there
//! and which are greyed: Copy needs a selection, the link entries a link under the pointer, the
//! pane entries beyond the two splits a tab that is already split.

use crate::core::config::{Action, KeyMap};
use crate::core::settings::chords::chord_caps;

/// What an entry does when picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// A key-binding action, run as the key would run it.
    Run(Action),
    /// Open the link that was under the pointer.
    OpenLink,
    /// Copy the address of that link.
    CopyLink,
    /// Close the tab at this place of the strip.
    CloseTab(usize),
    /// Close every tab but the one at this place.
    CloseOtherTabs(usize),
    /// Open a tab with profile `n` of the "+" menu (from 1).
    Profile(u8),
    /// Go to the tab at this place of the strip.
    SelectTab(usize),
    /// Open a tab with this one of the extra entries the command palette found (a shell the
    /// profiles hide, an `ssh` host).
    Launch(usize),
    /// Open the settings on the page that creates and edits profiles.
    EditProfiles,
    /// Run the entry at this place among the ones the mods added to the command palette.
    Mod(usize),
}

/// One line of a menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// A line between groups.
    Separator,
    /// Something to pick.
    Item {
        /// The label.
        text: String,
        /// The key bound to the command (`Ctrl+Shift+C`), shown at the right; may be empty.
        key: String,
        /// False: shown greyed and cannot be picked.
        enabled: bool,
        /// What picking it does.
        command: Command,
    },
}

/// What is under the pointer of a pane's menu.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PaneContext {
    /// There is selected text.
    pub selection: bool,
    /// The pointer is over a link.
    pub link: bool,
    /// The tab shows more than one pane (or one zoomed).
    pub split: bool,
}

/// The key shown beside an entry that runs `action`: of the chords bound to it, the one with
/// the shortest key name (`Ctrl+Shift+C` rather than `Ctrl+Ins`); empty when none is bound.
pub fn key_label(action: Action, keys: &KeyMap) -> String {
    keys.iter()
        .filter(|(_, a)| **a == action)
        .map(|(chord, _)| chord_caps(chord))
        .min_by_key(|caps| caps.last().map_or(usize::MAX, |key| key.chars().count()))
        .map_or_else(String::new, |caps| caps.join("+"))
}

fn item(text: &str, command: Command, enabled: bool, keys: &KeyMap) -> Entry {
    let key = match command {
        Command::Run(action) => key_label(action, keys),
        Command::Profile(n @ 1..=9) => key_label(Action::NewTabProfile(n), keys),
        _ => String::new(),
    };
    Entry::Item {
        text: text.to_string(),
        key,
        enabled,
        command,
    }
}

/// The menu of a pane. `keys` gives the shortcut shown beside each entry.
pub fn pane_menu(ctx: PaneContext, keys: &KeyMap) -> Vec<Entry> {
    use Action::*;
    let run = |text: &str, action: Action| item(text, Command::Run(action), true, keys);
    let mut out = Vec::new();
    if ctx.link {
        out.push(item("Open link", Command::OpenLink, true, keys));
        out.push(item("Copy link", Command::CopyLink, true, keys));
        out.push(Entry::Separator);
    }
    out.push(item("Copy", Command::Run(Copy), ctx.selection, keys));
    out.push(run("Paste", Paste));
    out.push(Entry::Separator);
    out.push(run("Find", Search));
    out.push(Entry::Separator);
    out.push(run("Split right", SplitVertical));
    out.push(run("Split down", SplitHorizontal));
    if ctx.split {
        out.push(run("Zoom pane", ToggleZoomPane));
        out.push(run("Close pane", ClosePane));
    }
    out.push(Entry::Separator);
    out.push(run("New tab", NewTab));
    out.push(run("Close tab", CloseTab));
    out.push(Entry::Separator);
    out.push(run("Command palette", CommandPalette));
    out.push(run("Settings", OpenSettings));
    out
}

/// The menu of the tab at place `index` of a strip with `count` tabs. The tab is made the
/// active one before the menu shows, so the move entries are the key-binding actions.
pub fn tab_menu(index: usize, count: usize, keys: &KeyMap) -> Vec<Entry> {
    use Action::*;
    vec![
        item("New tab", Command::Run(NewTab), true, keys),
        Entry::Separator,
        item("Move left", Command::Run(MoveTabLeft), index > 0, keys),
        item(
            "Move right",
            Command::Run(MoveTabRight),
            index + 1 < count,
            keys,
        ),
        Entry::Separator,
        item("Close tab", Command::CloseTab(index), true, keys),
        item(
            "Close other tabs",
            Command::CloseOtherTabs(index),
            count > 1,
            keys,
        ),
    ]
}

/// What the entry that opens the profile editor says, in the "+" menu and in the palette.
pub const EDIT_PROFILES: &str = "Edit profiles...";

/// The menu of the "+" button: one entry per profile, the first nine with their shortcut, and
/// below them the way to the page that creates and edits profiles.
pub fn profile_menu(names: &[String], keys: &KeyMap) -> Vec<Entry> {
    let mut out: Vec<Entry> = names
        .iter()
        .enumerate()
        .map(|(i, name)| item(name, Command::Profile((i + 1).min(255) as u8), true, keys))
        .collect();
    if !out.is_empty() {
        out.push(Entry::Separator);
    }
    out.push(item(EDIT_PROFILES, Command::EditProfiles, true, keys));
    out
}

/// The command of the entry with id `id` (its place in `entries` plus one; 0 is "nothing
/// picked"), if it can be picked.
pub fn command(entries: &[Entry], id: usize) -> Option<Command> {
    match entries.get(id.checked_sub(1)?)? {
        Entry::Item {
            enabled: true,
            command,
            ..
        } => Some(*command),
        _ => None,
    }
}

/// Sizes of a menu's parts in pixels at 96 DPI (see [`Sizes::scaled`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sizes {
    /// Space left and right of an entry's text.
    pub pad_x: i32,
    /// Space above and below an entry's text.
    pub pad_y: i32,
    /// Smallest space between the label and the key.
    pub gap: i32,
    /// Height of a separator's row (the line is drawn in its middle).
    pub separator: i32,
    /// Inset of the highlight from the entry's edges.
    pub inset: i32,
    /// Narrowest a menu gets.
    pub min_width: i32,
}

impl Sizes {
    /// The sizes at 96 DPI.
    pub const BASE: Sizes = Sizes {
        pad_x: 14,
        pad_y: 6,
        gap: 28,
        separator: 9,
        inset: 3,
        min_width: 160,
    };

    /// The sizes at `dpi`.
    pub fn scaled(dpi: u32) -> Sizes {
        let s = |v: i32| (v * dpi as i32 + 48) / 96;
        let b = Sizes::BASE;
        Sizes {
            pad_x: s(b.pad_x),
            pad_y: s(b.pad_y),
            gap: s(b.gap),
            separator: s(b.separator),
            inset: s(b.inset),
            min_width: s(b.min_width),
        }
    }

    /// Width and height of `entry`, given the widths of its label and key and the height of
    /// a line of text. Every entry asks for the room its own text needs; the menu is as wide
    /// as its widest entry.
    pub fn entry_size(&self, entry: &Entry, text_w: i32, key_w: i32, text_h: i32) -> (i32, i32) {
        match entry {
            Entry::Separator => (self.min_width, self.separator),
            Entry::Item { .. } => {
                let key = if key_w > 0 { self.gap + key_w } else { 0 };
                let w = 2 * self.pad_x + text_w + key;
                (w.max(self.min_width), text_h + 2 * self.pad_y)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::Config;

    fn labels(list: &[Entry]) -> Vec<String> {
        list.iter()
            .map(|e| match e {
                Entry::Separator => "-".to_string(),
                Entry::Item { text, enabled, .. } => {
                    format!("{text}{}", if *enabled { "" } else { " (off)" })
                }
            })
            .collect()
    }

    #[test]
    fn a_single_pane_without_selection_has_copy_greyed_and_no_pane_entries() {
        let keys = Config::default().keys;
        assert_eq!(
            labels(&pane_menu(PaneContext::default(), &keys)),
            [
                "Copy (off)",
                "Paste",
                "-",
                "Find",
                "-",
                "Split right",
                "Split down",
                "-",
                "New tab",
                "Close tab",
                "-",
                "Command palette",
                "Settings"
            ]
        );
    }

    #[test]
    fn a_split_tab_with_a_selection_over_a_link_has_everything() {
        let keys = Config::default().keys;
        let ctx = PaneContext {
            selection: true,
            link: true,
            split: true,
        };
        let names = labels(&pane_menu(ctx, &keys));
        assert_eq!(names[..4], ["Open link", "Copy link", "-", "Copy"]);
        assert!(names.contains(&"Zoom pane".to_string()));
        assert!(names.contains(&"Close pane".to_string()));
        assert!(!names.iter().any(|n| n.ends_with("(off)")));
    }

    #[test]
    fn ids_lead_to_the_commands_and_greyed_entries_separators_and_zero_to_nothing() {
        let list = pane_menu(PaneContext::default(), &Config::default().keys);
        assert_eq!(command(&list, 0), None);
        assert_eq!(command(&list, 1), None, "Copy is greyed");
        assert_eq!(command(&list, 2), Some(Command::Run(Action::Paste)));
        assert_eq!(command(&list, 3), None, "a separator");
        assert_eq!(
            command(&list, list.len()),
            Some(Command::Run(Action::OpenSettings))
        );
        assert_eq!(command(&list, list.len() + 1), None);
    }

    #[test]
    fn the_bound_key_is_shown_and_an_unbound_action_has_none() {
        let mut keys = Config::default().keys;
        let key_of = |list: &[Entry], label: &str| {
            list.iter()
                .find_map(|e| match e {
                    Entry::Item { text, key, .. } if text == label => Some(key.clone()),
                    _ => None,
                })
                .unwrap()
        };
        let list = pane_menu(PaneContext::default(), &keys);
        // Of Shift+Ins and Ctrl+Shift+V, the one with the letter.
        assert_eq!(key_of(&list, "Paste"), "Ctrl+Shift+V");
        while let Some(chord) = keys.chord_of(Action::Paste) {
            keys.remove(&chord);
        }
        let list = pane_menu(PaneContext::default(), &keys);
        assert_eq!(key_of(&list, "Paste"), "");
    }

    #[test]
    fn a_tab_menu_greys_the_moves_at_the_ends_and_close_others_when_alone() {
        let keys = Config::default().keys;
        assert_eq!(
            labels(&tab_menu(0, 1, &keys)),
            [
                "New tab",
                "-",
                "Move left (off)",
                "Move right (off)",
                "-",
                "Close tab",
                "Close other tabs (off)"
            ]
        );
        let middle = tab_menu(1, 3, &keys);
        assert!(!labels(&middle).iter().any(|n| n.ends_with("(off)")));
        assert_eq!(command(&middle, 6), Some(Command::CloseTab(1)));
        assert_eq!(command(&middle, 7), Some(Command::CloseOtherTabs(1)));
        assert!(labels(&tab_menu(2, 3, &keys)).contains(&"Move right (off)".to_string()));
    }

    #[test]
    fn the_profile_menu_numbers_the_profiles_from_one() {
        let names = vec!["PowerShell".to_string(), "cmd".to_string()];
        let list = profile_menu(&names, &Config::default().keys);
        assert_eq!(labels(&list), ["PowerShell", "cmd", "-", EDIT_PROFILES]);
        assert_eq!(command(&list, 2), Some(Command::Profile(2)));
        assert_eq!(command(&list, 4), Some(Command::EditProfiles));
        // With no profile at all the menu still leads to the editor.
        let empty = profile_menu(&[], &Config::default().keys);
        assert_eq!(labels(&empty), [EDIT_PROFILES]);
    }

    #[test]
    fn an_entry_is_as_wide_as_its_text_and_key_and_never_narrower_than_the_minimum() {
        let s = Sizes::BASE;
        let it = item("Copy", Command::OpenLink, true, &KeyMap::default());
        assert_eq!(
            s.entry_size(&it, 10, 0, 16),
            (s.min_width, 16 + 2 * s.pad_y)
        );
        assert_eq!(
            s.entry_size(&it, 120, 80, 16).0,
            2 * s.pad_x + 120 + s.gap + 80
        );
        assert_eq!(s.entry_size(&Entry::Separator, 0, 0, 16).1, s.separator);
        // 150 %: every part grows with the DPI.
        let big = Sizes::scaled(144);
        assert_eq!(big.pad_x, 21);
        assert_eq!(big.min_width, 240);
    }
}
