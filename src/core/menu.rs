//! The context menu of a pane: which entries it has for the state under the pointer.
//!
//! The entries are a fixed table of key-binding actions ([`ITEMS`]); an entry's id is its place in
//! the table plus one (0 is "nothing picked"), so the platform layer can show the menu, get an
//! id back and run [`action`] of it. What changes with the state is which entries are there and
//! which are greyed: Copy needs a selection, and the pane entries beyond the two splits only
//! make sense in a tab that is already split.

use crate::core::config::{Action, KeyMap};
use crate::core::settings::chords::chord_caps;

/// Every entry the menu can have: its label and what it runs.
pub const ITEMS: &[(&str, Action)] = &[
    ("Copy", Action::Copy),
    ("Paste", Action::Paste),
    ("Find", Action::Search),
    ("Split right", Action::SplitVertical),
    ("Split down", Action::SplitHorizontal),
    ("Zoom pane", Action::ToggleZoomPane),
    ("Close pane", Action::ClosePane),
    ("New tab", Action::NewTab),
    ("Close tab", Action::CloseTab),
    ("Settings", Action::OpenSettings),
];

/// One line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    /// A line between groups.
    Separator,
    /// An entry of [`ITEMS`].
    Item {
        /// Its id (place in [`ITEMS`] plus one).
        id: usize,
        /// The label, with the key bound to the action after a tab (shown right-aligned).
        text: String,
        /// False: shown greyed and cannot be picked.
        enabled: bool,
    },
}

/// The action of entry `id`.
pub fn action(id: usize) -> Option<Action> {
    ITEMS.get(id.checked_sub(1)?).map(|(_, a)| *a)
}

/// The menu for a pane. `selection`: there is selected text; `split`: the tab shows more than
/// one pane (or one zoomed). `keys` gives the shortcut shown beside each entry.
pub fn entries(selection: bool, split: bool, keys: &KeyMap) -> Vec<Entry> {
    let mut out = Vec::new();
    for (i, (label, act)) in ITEMS.iter().enumerate() {
        let pane_only = matches!(act, Action::ToggleZoomPane | Action::ClosePane);
        if pane_only && !split {
            continue;
        }
        if matches!(
            act,
            Action::Search | Action::SplitVertical | Action::NewTab | Action::OpenSettings
        ) {
            out.push(Entry::Separator);
        }
        let text = match keys.chord_of(*act) {
            Some(chord) => format!("{label}\t{}", chord_caps(&chord).join("+")),
            None => (*label).to_string(),
        };
        out.push(Entry::Item {
            id: i + 1,
            text,
            enabled: selection || *act != Action::Copy,
        });
    }
    out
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
                    let label = text.split('\t').next().unwrap_or_default();
                    format!("{label}{}", if *enabled { "" } else { " (off)" })
                }
            })
            .collect()
    }

    #[test]
    fn a_single_pane_without_selection_has_copy_greyed_and_no_pane_entries() {
        let keys = Config::default().keys;
        assert_eq!(
            labels(&entries(false, false, &keys)),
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
                "Settings"
            ]
        );
    }

    #[test]
    fn a_split_tab_with_a_selection_has_everything() {
        let keys = Config::default().keys;
        let list = entries(true, true, &keys);
        let names = labels(&list);
        assert_eq!(names[0], "Copy");
        assert!(names.contains(&"Zoom pane".to_string()));
        assert!(names.contains(&"Close pane".to_string()));
        assert!(!names.iter().any(|n| n.ends_with("(off)")));
    }

    #[test]
    fn ids_lead_back_to_the_actions_and_zero_is_nothing() {
        assert_eq!(action(0), None);
        assert_eq!(action(ITEMS.len() + 1), None);
        for entry in entries(true, true, &Config::default().keys) {
            if let Entry::Item { id, text, .. } = entry {
                let label = text.split('\t').next().unwrap_or_default();
                assert_eq!(Some(ITEMS[id - 1].1), action(id));
                assert_eq!(ITEMS[id - 1].0, label);
            }
        }
    }

    #[test]
    fn the_bound_key_is_shown_after_a_tab_and_an_unbound_action_has_none() {
        let mut keys = Config::default().keys;
        let paste = entries(false, false, &keys)
            .into_iter()
            .find_map(|e| match e {
                Entry::Item { text, .. } if text.starts_with("Paste") => Some(text),
                _ => None,
            })
            .unwrap();
        let chord = keys
            .chord_of(Action::Paste)
            .expect("paste is bound by default");
        assert_eq!(paste, format!("Paste\t{}", chord_caps(&chord).join("+")));
        while let Some(chord) = keys.chord_of(Action::Paste) {
            keys.remove(&chord);
        }
        assert!(entries(false, false, &keys).contains(&Entry::Item {
            id: 2,
            text: "Paste".into(),
            enabled: true
        }));
    }
}
