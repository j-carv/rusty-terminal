//! Events the host dispatches to mods, their stable Luau names, and the subscriptions per mod.
//!
//! The host asks [`Subscriptions::listens`] before it builds an event, so an event nobody
//! subscribed to costs one bit test. Subscriptions are explicit: nothing is delivered by default,
//! `output_line` included, since it fires for every line of output.

use super::actions::{Permission, Permissions};
use super::value::Value;
use crate::core::config::{KeyChord, KeyName};

/// A tab, as the host numbers it. Ids are not reused while a mod may still hold one.
pub type TabId = u32;
/// A pane, as the host numbers it.
pub type PaneId = u32;

/// The kinds of event. A kind's index in this list is its bit in a subscription mask.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EventKind {
    Startup,
    Shutdown,
    TabOpened,
    TabClosed,
    TabFocused,
    PaneOpened,
    PaneClosed,
    PaneFocused,
    Resize,
    TitleChanged,
    Bell,
    CwdChanged,
    CommandStarted,
    CommandFinished,
    Key,
    SelectionChanged,
    ConfigReloaded,
    OutputLine,
}

impl EventKind {
    /// Every kind, in declaration order.
    pub const ALL: [EventKind; 18] = [
        EventKind::Startup,
        EventKind::Shutdown,
        EventKind::TabOpened,
        EventKind::TabClosed,
        EventKind::TabFocused,
        EventKind::PaneOpened,
        EventKind::PaneClosed,
        EventKind::PaneFocused,
        EventKind::Resize,
        EventKind::TitleChanged,
        EventKind::Bell,
        EventKind::CwdChanged,
        EventKind::CommandStarted,
        EventKind::CommandFinished,
        EventKind::Key,
        EventKind::SelectionChanged,
        EventKind::ConfigReloaded,
        EventKind::OutputLine,
    ];

    /// The name Luau code uses, such as `"tab_opened"`.
    pub fn name(self) -> &'static str {
        match self {
            EventKind::Startup => "startup",
            EventKind::Shutdown => "shutdown",
            EventKind::TabOpened => "tab_opened",
            EventKind::TabClosed => "tab_closed",
            EventKind::TabFocused => "tab_focused",
            EventKind::PaneOpened => "pane_opened",
            EventKind::PaneClosed => "pane_closed",
            EventKind::PaneFocused => "pane_focused",
            EventKind::Resize => "resize",
            EventKind::TitleChanged => "title_changed",
            EventKind::Bell => "bell",
            EventKind::CwdChanged => "cwd_changed",
            EventKind::CommandStarted => "command_started",
            EventKind::CommandFinished => "command_finished",
            EventKind::Key => "key",
            EventKind::SelectionChanged => "selection_changed",
            EventKind::ConfigReloaded => "config_reloaded",
            EventKind::OutputLine => "output_line",
        }
    }

    /// The kind with this Luau name, if there is one.
    pub fn from_name(name: &str) -> Option<EventKind> {
        EventKind::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// The permission a mod needs to subscribe to this kind, if any. Only `output_line` carries
    /// what is shown in a pane, so only it needs one.
    pub fn permission(self) -> Option<Permission> {
        match self {
            EventKind::OutputLine => Some(Permission::PaneText),
            _ => None,
        }
    }

    /// The permission a mod with `granted` lacks to subscribe to this kind, if it lacks one.
    pub fn missing(self, granted: Permissions) -> Option<Permission> {
        self.permission()
            .filter(|permission| !granted.has(*permission))
    }

    fn bit(self) -> u32 {
        1 << (self as u32)
    }
}

/// A pane and the tab it sits in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneRef {
    pub tab: TabId,
    pub pane: PaneId,
}

/// A pane's new size in cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneSize {
    pub pane: PaneId,
    pub tab: TabId,
    pub cols: u16,
    pub rows: u16,
}

/// A pane's new title (OSC 0 or 2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneTitle {
    pub pane: PaneId,
    pub tab: TabId,
    pub title: String,
}

/// A pane's new working directory (OSC 7 or 9;9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaneCwd {
    pub pane: PaneId,
    pub tab: TabId,
    pub cwd: String,
}

/// A command that finished in a pane (OSC 133 D). `exit_code` is `None` when the shell did not
/// report one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandEnd {
    pub pane: PaneId,
    pub tab: TabId,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
}

/// A key press, before the host encodes it for the program. A mod may consume it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyPress {
    pub pane: PaneId,
    pub chord: KeyChord,
}

/// A selection in a pane started or cleared.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SelectionChange {
    pub pane: PaneId,
    pub tab: TabId,
    pub active: bool,
}

/// One line of output from a pane. Only sent to mods that subscribe to `output_line`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputLine {
    pub pane: PaneId,
    pub text: String,
}

/// An event with its payload, as the host hands it to a mod.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Startup,
    Shutdown,
    TabOpened(TabId),
    TabClosed(TabId),
    TabFocused(TabId),
    PaneOpened(PaneRef),
    PaneClosed(PaneRef),
    PaneFocused(PaneRef),
    Resize(PaneSize),
    TitleChanged(PaneTitle),
    Bell(PaneRef),
    CwdChanged(PaneCwd),
    CommandStarted(PaneRef),
    CommandFinished(CommandEnd),
    Key(KeyPress),
    SelectionChanged(SelectionChange),
    ConfigReloaded,
    OutputLine(OutputLine),
}

impl Event {
    /// The table a mod receives for this event: its fields by name (docs/MODS.md, section 8).
    /// A field the host does not know yet is left out, and so is one that is absent (nil).
    pub fn payload(&self) -> Value {
        let fields: Vec<(&str, Value)> = match self {
            Event::Startup | Event::Shutdown | Event::ConfigReloaded => Vec::new(),
            Event::TabOpened(tab) | Event::TabClosed(tab) | Event::TabFocused(tab) => {
                vec![("tab", number(*tab))]
            }
            Event::PaneOpened(at) | Event::PaneClosed(at) | Event::PaneFocused(at) => {
                vec![("pane", number(at.pane)), ("tab", number(at.tab))]
            }
            Event::Resize(size) => {
                let mut fields = pane_ref(PaneRef {
                    tab: size.tab,
                    pane: size.pane,
                });
                fields.push(("cols", number(u32::from(size.cols))));
                fields.push(("rows", number(u32::from(size.rows))));
                fields
            }
            Event::TitleChanged(title) => {
                let mut fields = pane_ref(PaneRef {
                    tab: title.tab,
                    pane: title.pane,
                });
                fields.push(("title", Value::Str(title.title.clone())));
                fields
            }
            Event::Bell(at) | Event::CommandStarted(at) => pane_ref(*at),
            Event::CwdChanged(cwd) => {
                let mut fields = pane_ref(PaneRef {
                    tab: cwd.tab,
                    pane: cwd.pane,
                });
                fields.push(("cwd", Value::Str(cwd.cwd.clone())));
                fields
            }
            Event::CommandFinished(end) => {
                let mut fields = vec![
                    ("pane", number(end.pane)),
                    ("tab", number(end.tab)),
                    ("duration_ms", Value::Number(end.duration_ms as f64)),
                ];
                if let Some(code) = end.exit_code {
                    fields.push(("exit_code", Value::Number(f64::from(code))));
                }
                fields
            }
            Event::Key(press) => vec![
                ("pane", number(press.pane)),
                ("key", Value::Str(key_name(press.chord.key))),
                ("ctrl", Value::Bool(press.chord.ctrl)),
                ("alt", Value::Bool(press.chord.alt)),
                ("shift", Value::Bool(press.chord.shift)),
            ],
            Event::SelectionChanged(change) => {
                let mut fields = pane_ref(PaneRef {
                    tab: change.tab,
                    pane: change.pane,
                });
                fields.push(("active", Value::Bool(change.active)));
                fields
            }
            Event::OutputLine(line) => vec![
                ("pane", number(line.pane)),
                ("text", Value::Str(line.text.clone())),
            ],
        };
        Value::Map(
            fields
                .into_iter()
                .map(|(name, value)| (name.to_string(), value))
                .collect(),
        )
    }

    /// The kind of this event, which decides who listens to it.
    pub fn kind(&self) -> EventKind {
        match self {
            Event::Startup => EventKind::Startup,
            Event::Shutdown => EventKind::Shutdown,
            Event::TabOpened(_) => EventKind::TabOpened,
            Event::TabClosed(_) => EventKind::TabClosed,
            Event::TabFocused(_) => EventKind::TabFocused,
            Event::PaneOpened(_) => EventKind::PaneOpened,
            Event::PaneClosed(_) => EventKind::PaneClosed,
            Event::PaneFocused(_) => EventKind::PaneFocused,
            Event::Resize(_) => EventKind::Resize,
            Event::TitleChanged(_) => EventKind::TitleChanged,
            Event::Bell(_) => EventKind::Bell,
            Event::CwdChanged(_) => EventKind::CwdChanged,
            Event::CommandStarted(_) => EventKind::CommandStarted,
            Event::CommandFinished(_) => EventKind::CommandFinished,
            Event::Key(_) => EventKind::Key,
            Event::SelectionChanged(_) => EventKind::SelectionChanged,
            Event::ConfigReloaded => EventKind::ConfigReloaded,
            Event::OutputLine(_) => EventKind::OutputLine,
        }
    }
}

/// What a mod answers to a key press. `Consume` stops the key from reaching the program (and
/// from the host's own bindings, if the host applies it that way).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Consume,
}

/// Which mods subscribe to which events. Mods are kept in the order they were added, which is
/// the order the host dispatches in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Subscriptions {
    /// Mod id and its subscription mask, in the order the mods were added.
    mods: Vec<(String, u32)>,
    /// Union of all the masks. `listens` reads only this.
    any: u32,
}

impl Subscriptions {
    /// Adds a mod with no subscriptions. Returns false if a mod with this id is already there.
    pub fn add_mod(&mut self, id: &str) -> bool {
        if self.position(id).is_some() {
            return false;
        }
        self.mods.push((id.to_string(), 0));
        true
    }

    /// Removes a mod and all its subscriptions. Returns false if there was no such mod.
    pub fn remove_mod(&mut self, id: &str) -> bool {
        let Some(at) = self.position(id) else {
            return false;
        };
        self.mods.remove(at);
        self.recompute_any();
        true
    }

    /// Subscribes mod `id` to `kind`. Returns false if there is no such mod. Subscribing twice
    /// is harmless.
    pub fn subscribe(&mut self, id: &str, kind: EventKind) -> bool {
        self.set(id, kind, true)
    }

    /// Unsubscribes mod `id` from `kind`. Returns false if there is no such mod.
    pub fn unsubscribe(&mut self, id: &str, kind: EventKind) -> bool {
        self.set(id, kind, false)
    }

    /// Whether any mod listens to `kind`. The host checks this before it builds the event.
    pub fn listens(&self, kind: EventKind) -> bool {
        self.any & kind.bit() != 0
    }

    /// Whether mod `id` subscribes to `kind`.
    pub fn is_subscribed(&self, id: &str, kind: EventKind) -> bool {
        self.position(id)
            .is_some_and(|at| self.mods[at].1 & kind.bit() != 0)
    }

    /// The mods that listen to `kind`, in dispatch order.
    pub fn listeners(&self, kind: EventKind) -> impl Iterator<Item = &str> + '_ {
        let bit = kind.bit();
        self.mods
            .iter()
            .filter(move |(_, mask)| mask & bit != 0)
            .map(|(id, _)| id.as_str())
    }

    fn position(&self, id: &str) -> Option<usize> {
        self.mods.iter().position(|(name, _)| name.as_str() == id)
    }

    fn set(&mut self, id: &str, kind: EventKind, on: bool) -> bool {
        let Some(at) = self.position(id) else {
            return false;
        };
        let bit = kind.bit();
        if on {
            self.mods[at].1 |= bit;
            self.any |= bit;
        } else {
            self.mods[at].1 &= !bit;
            self.recompute_any();
        }
        true
    }

    fn recompute_any(&mut self) {
        self.any = self.mods.iter().fold(0, |any, (_, mask)| any | *mask);
    }
}

/// The `pane` and `tab` fields of an event about a pane.
fn pane_ref(at: PaneRef) -> Vec<(&'static str, Value)> {
    vec![("pane", number(at.pane)), ("tab", number(at.tab))]
}

/// A pane, tab or other id as a number.
fn number(id: u32) -> Value {
    Value::Number(f64::from(id))
}

/// The name a key has in `[keys]` and in mods (`a`, `f12`, `pageup`, `plus`...).
fn key_name(key: KeyName) -> String {
    let named = match key {
        KeyName::Char(c) => return c.to_string(),
        KeyName::F(n) => return format!("f{n}"),
        KeyName::Up => "up",
        KeyName::Down => "down",
        KeyName::Left => "left",
        KeyName::Right => "right",
        KeyName::Tab => "tab",
        KeyName::Enter => "enter",
        KeyName::Escape => "escape",
        KeyName::Space => "space",
        KeyName::Backspace => "backspace",
        KeyName::Home => "home",
        KeyName::End => "end",
        KeyName::PageUp => "pageup",
        KeyName::PageDown => "pagedown",
        KeyName::Insert => "insert",
        KeyName::Delete => "delete",
        KeyName::Plus => "plus",
        KeyName::Minus => "minus",
        KeyName::Comma => "comma",
        KeyName::Period => "period",
    };
    named.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::KeyName;

    fn field<'a>(payload: &'a Value, name: &str) -> Option<&'a Value> {
        match payload {
            Value::Map(pairs) => pairs.iter().find(|(key, _)| key == name).map(|(_, v)| v),
            _ => None,
        }
    }

    #[test]
    fn payloads_carry_the_fields_of_docs_mods_section_8() {
        let tab = Event::TabOpened(3).payload();
        assert_eq!(field(&tab, "tab"), Some(&Value::Number(3.0)));
        assert_eq!(field(&tab, "cwd"), None);

        let finished = Event::CommandFinished(CommandEnd {
            pane: 2,
            tab: 1,
            exit_code: None,
            duration_ms: 750,
        })
        .payload();
        assert_eq!(field(&finished, "duration_ms"), Some(&Value::Number(750.0)));
        assert_eq!(field(&finished, "exit_code"), None);
        let failed = Event::CommandFinished(CommandEnd {
            pane: 2,
            tab: 1,
            exit_code: Some(-1),
            duration_ms: 0,
        })
        .payload();
        assert_eq!(field(&failed, "exit_code"), Some(&Value::Number(-1.0)));

        let key = Event::Key(KeyPress {
            pane: 4,
            chord: KeyChord {
                ctrl: true,
                alt: false,
                shift: true,
                key: KeyName::F(12),
            },
        })
        .payload();
        assert_eq!(field(&key, "key"), Some(&Value::Str("f12".into())));
        assert_eq!(field(&key, "ctrl"), Some(&Value::Bool(true)));
        assert_eq!(field(&key, "shift"), Some(&Value::Bool(true)));

        let text = Event::OutputLine(OutputLine {
            pane: 1,
            text: "ok".into(),
        })
        .payload();
        assert_eq!(field(&text, "text"), Some(&Value::Str("ok".into())));
        assert_eq!(Event::Startup.payload(), Value::Map(Vec::new()));
    }

    #[test]
    fn every_payload_is_a_valid_value() {
        let events = [
            Event::Startup,
            Event::Shutdown,
            Event::TabOpened(1),
            Event::TabClosed(1),
            Event::TabFocused(1),
            Event::PaneOpened(PaneRef { tab: 1, pane: 2 }),
            Event::PaneClosed(PaneRef { tab: 1, pane: 2 }),
            Event::PaneFocused(PaneRef { tab: 1, pane: 2 }),
            Event::Resize(PaneSize {
                pane: 2,
                tab: 1,
                cols: 80,
                rows: 24,
            }),
            Event::TitleChanged(PaneTitle {
                pane: 2,
                tab: 1,
                title: "build".into(),
            }),
            Event::Bell(PaneRef { tab: 1, pane: 2 }),
            Event::CwdChanged(PaneCwd {
                pane: 2,
                tab: 1,
                cwd: "C:\\src".into(),
            }),
            Event::CommandStarted(PaneRef { tab: 1, pane: 2 }),
            Event::CommandFinished(CommandEnd {
                pane: 2,
                tab: 1,
                exit_code: Some(0),
                duration_ms: 5,
            }),
            Event::SelectionChanged(SelectionChange {
                pane: 2,
                tab: 1,
                active: true,
            }),
            Event::ConfigReloaded,
            Event::OutputLine(OutputLine {
                pane: 2,
                text: "line".into(),
            }),
        ];
        for event in events {
            let payload = event.payload();
            assert!(super::super::value::encode(&payload).is_ok(), "{event:?}");
        }
    }

    #[test]
    fn only_output_lines_need_a_permission() {
        for kind in EventKind::ALL {
            let expected = (kind == EventKind::OutputLine).then_some(Permission::PaneText);
            assert_eq!(kind.permission(), expected, "{kind:?}");
        }
        let none = Permissions::default();
        assert_eq!(
            EventKind::OutputLine.missing(none),
            Some(Permission::PaneText)
        );
        assert_eq!(EventKind::TabOpened.missing(none), None);
        let reader = none.with(Permission::PaneText);
        assert_eq!(EventKind::OutputLine.missing(reader), None);
    }

    #[test]
    fn all_lists_every_kind_once_in_bit_order() {
        for (index, kind) in EventKind::ALL.iter().enumerate() {
            assert_eq!(*kind as usize, index, "{kind:?} is out of order");
        }
    }

    #[test]
    fn names_round_trip_and_are_stable() {
        for kind in EventKind::ALL {
            assert_eq!(EventKind::from_name(kind.name()), Some(kind));
        }
        assert_eq!(EventKind::TabOpened.name(), "tab_opened");
        assert_eq!(EventKind::CommandFinished.name(), "command_finished");
        assert_eq!(EventKind::OutputLine.name(), "output_line");
        assert_eq!(EventKind::from_name("tab_opened "), None);
        assert_eq!(EventKind::from_name("TabOpened"), None);
        assert_eq!(EventKind::from_name(""), None);
    }

    #[test]
    fn every_event_reports_its_kind() {
        let pane = PaneRef { tab: 1, pane: 2 };
        let chord = KeyChord {
            ctrl: true,
            alt: false,
            shift: false,
            key: KeyName::Char('t'),
        };
        let cases = [
            (Event::Startup, EventKind::Startup),
            (Event::Shutdown, EventKind::Shutdown),
            (Event::TabOpened(1), EventKind::TabOpened),
            (Event::TabClosed(1), EventKind::TabClosed),
            (Event::TabFocused(1), EventKind::TabFocused),
            (Event::PaneOpened(pane), EventKind::PaneOpened),
            (Event::PaneClosed(pane), EventKind::PaneClosed),
            (Event::PaneFocused(pane), EventKind::PaneFocused),
            (
                Event::Resize(PaneSize {
                    pane: 2,
                    tab: 1,
                    cols: 80,
                    rows: 24,
                }),
                EventKind::Resize,
            ),
            (
                Event::TitleChanged(PaneTitle {
                    pane: 2,
                    tab: 1,
                    title: "vim".into(),
                }),
                EventKind::TitleChanged,
            ),
            (Event::Bell(PaneRef { tab: 1, pane: 2 }), EventKind::Bell),
            (
                Event::CwdChanged(PaneCwd {
                    pane: 2,
                    tab: 1,
                    cwd: "C:".into(),
                }),
                EventKind::CwdChanged,
            ),
            (
                Event::CommandStarted(PaneRef { tab: 1, pane: 2 }),
                EventKind::CommandStarted,
            ),
            (
                Event::CommandFinished(CommandEnd {
                    pane: 2,
                    tab: 1,
                    exit_code: Some(1),
                    duration_ms: 7,
                }),
                EventKind::CommandFinished,
            ),
            (Event::Key(KeyPress { pane: 2, chord }), EventKind::Key),
            (
                Event::SelectionChanged(SelectionChange {
                    pane: 2,
                    tab: 1,
                    active: false,
                }),
                EventKind::SelectionChanged,
            ),
            (Event::ConfigReloaded, EventKind::ConfigReloaded),
            (
                Event::OutputLine(OutputLine {
                    pane: 2,
                    text: "ok".into(),
                }),
                EventKind::OutputLine,
            ),
        ];
        assert_eq!(cases.len(), EventKind::ALL.len());
        for (event, kind) in cases {
            assert_eq!(event.kind(), kind);
        }
    }

    #[test]
    fn nothing_listens_until_a_mod_subscribes() {
        let mut subs = Subscriptions::default();
        for kind in EventKind::ALL {
            assert!(!subs.listens(kind));
        }
        assert!(subs.add_mod("git"));
        for kind in EventKind::ALL {
            assert!(!subs.listens(kind), "{kind:?} must be opt-in");
        }
    }

    #[test]
    fn subscribe_and_unsubscribe_toggle_listening() {
        let mut subs = Subscriptions::default();
        subs.add_mod("git");
        assert!(subs.subscribe("git", EventKind::TabOpened));
        assert!(subs.listens(EventKind::TabOpened));
        assert!(!subs.listens(EventKind::TabClosed));
        assert!(subs.is_subscribed("git", EventKind::TabOpened));
        assert!(!subs.is_subscribed("git", EventKind::TabClosed));

        assert!(subs.unsubscribe("git", EventKind::TabOpened));
        assert!(!subs.listens(EventKind::TabOpened));
        assert!(!subs.is_subscribed("git", EventKind::TabOpened));
    }

    #[test]
    fn listening_stays_on_while_another_mod_still_subscribes() {
        let mut subs = Subscriptions::default();
        subs.add_mod("a");
        subs.add_mod("b");
        subs.subscribe("a", EventKind::Bell);
        subs.subscribe("b", EventKind::Bell);
        subs.unsubscribe("a", EventKind::Bell);
        assert!(subs.listens(EventKind::Bell));
        subs.unsubscribe("b", EventKind::Bell);
        assert!(!subs.listens(EventKind::Bell));
    }

    #[test]
    fn subscribing_twice_is_harmless() {
        let mut subs = Subscriptions::default();
        subs.add_mod("git");
        assert!(subs.subscribe("git", EventKind::Key));
        assert!(subs.subscribe("git", EventKind::Key));
        assert!(subs.unsubscribe("git", EventKind::Key));
        assert!(!subs.listens(EventKind::Key));
        assert!(subs.unsubscribe("git", EventKind::Key));
    }

    #[test]
    fn unknown_mods_are_refused() {
        let mut subs = Subscriptions::default();
        assert!(!subs.subscribe("ghost", EventKind::Bell));
        assert!(!subs.unsubscribe("ghost", EventKind::Bell));
        assert!(!subs.listens(EventKind::Bell));
        assert!(!subs.is_subscribed("ghost", EventKind::Bell));
        assert!(!subs.remove_mod("ghost"));
    }

    #[test]
    fn duplicate_mod_ids_are_refused() {
        let mut subs = Subscriptions::default();
        assert!(subs.add_mod("git"));
        assert!(!subs.add_mod("git"));
        assert_eq!(subs.listeners(EventKind::Bell).count(), 0);
    }

    #[test]
    fn removing_a_mod_drops_its_subscriptions() {
        let mut subs = Subscriptions::default();
        subs.add_mod("a");
        subs.add_mod("b");
        subs.subscribe("a", EventKind::Resize);
        subs.subscribe("b", EventKind::Startup);
        assert!(subs.remove_mod("a"));
        assert!(!subs.listens(EventKind::Resize));
        assert!(subs.listens(EventKind::Startup));
        assert!(subs.remove_mod("b"));
        assert!(!subs.listens(EventKind::Startup));
    }

    #[test]
    fn listeners_come_in_the_order_mods_were_added() {
        let mut subs = Subscriptions::default();
        for id in ["first", "second", "third"] {
            subs.add_mod(id);
        }
        subs.subscribe("third", EventKind::Bell);
        subs.subscribe("first", EventKind::Bell);
        let order: Vec<&str> = subs.listeners(EventKind::Bell).collect();
        assert_eq!(order, ["first", "third"]);
        assert_eq!(subs.listeners(EventKind::Shutdown).count(), 0);
    }
}
