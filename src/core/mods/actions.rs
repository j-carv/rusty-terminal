//! Requests a mod makes to the host, and the permissions that gate them.
//!
//! A request is data. The host calls [`Action::check`] before it acts on one: that validates the
//! content (lengths, characters, link schemes) and then checks the permission the manifest
//! granted. Requests that need no permission are validated as well, so a mod cannot make the host
//! hold unbounded data.

use super::events::{PaneId, TabId};
use crate::core::config::Rgb;
use std::fmt;

/// Longest name of an action, id, callback or setting key.
const ID_MAX: usize = 48;
/// Longest profile name.
const PROFILE_MAX: usize = 64;
/// Longest working directory.
const PATH_MAX: usize = 1024;
/// Longest tab title.
const TITLE_MAX: usize = 200;
/// Longest notification.
const NOTIFY_MAX: usize = 512;
/// Longest status segment text, palette title or setting label.
const LABEL_MAX: usize = 80;
/// Longest text typed into a pane.
const SEND_MAX: usize = 64 * 1024;
/// Longest text copied to the clipboard.
const COPY_MAX: usize = 1024 * 1024;
/// Longest link.
const URL_MAX: usize = 2048;
/// Longest chord, such as `ctrl+shift+f12`.
const CHORD_MAX: usize = 64;
/// Longest text value a text setting may declare.
const TEXT_SETTING_MAX: u32 = 4096;

/// A permission a manifest can grant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// Read and write the clipboard: `copy_text`, and the `copy`, `copy_last_output` and `paste`
    /// built-in actions.
    Clipboard,
    /// Open local files: `file:` links.
    FsRead,
    /// Start programs and type into them: new tabs and splits, `send_text`.
    Spawn,
    /// Read what is shown in the panes: the `output_line` event, and the text reads
    /// (`rusty.pane.text`, `last_output`, `selection`). Reading text is never free.
    PaneText,
}

impl Permission {
    /// Every permission, in bit order.
    pub const ALL: [Permission; 4] = [
        Permission::Clipboard,
        Permission::FsRead,
        Permission::Spawn,
        Permission::PaneText,
    ];

    /// The name a manifest uses, such as `"fs_read"`.
    pub fn name(self) -> &'static str {
        match self {
            Permission::Clipboard => "clipboard",
            Permission::FsRead => "fs_read",
            Permission::Spawn => "spawn",
            Permission::PaneText => "pane_text",
        }
    }

    /// The permission a manifest name stands for, if there is one.
    pub fn from_name(name: &str) -> Option<Permission> {
        Permission::ALL.into_iter().find(|p| p.name() == name)
    }

    fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// The permissions a mod was granted. Nothing is granted by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Permissions(u8);

impl Permissions {
    /// These permissions plus `permission`.
    pub fn with(self, permission: Permission) -> Permissions {
        Permissions(self.0 | permission.bit())
    }

    /// Whether `permission` is granted.
    pub fn has(self, permission: Permission) -> bool {
        self.0 & permission.bit() != 0
    }

    /// Whether the mod may make `action`. Says nothing about whether the content is valid; see
    /// [`Action::check`] for both.
    pub fn allows(self, action: &Action) -> bool {
        match required(action) {
            None => true,
            Some(permission) => self.has(permission),
        }
    }
}

/// A request a mod makes to the host.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// Run a built-in action by its config name, such as `"toggle_zoom_pane"`.
    RunAction(String),
    /// Type `text` into a pane, as if the user had pasted it.
    SendText { pane: PaneId, text: String },
    /// Open a tab with a profile (by config name) in `cwd`. `None` means the defaults.
    OpenTab {
        profile: Option<String>,
        cwd: Option<String>,
    },
    /// Split the focused pane. `vertical` puts the new pane beside it.
    Split { vertical: bool },
    /// Set a tab's title. An empty title means the host's own title again.
    SetTitle { tab: TabId, title: String },
    /// Show a notification.
    Notify(String),
    /// Put text on the clipboard.
    CopyText(String),
    /// Open a link. Only `http:`, `https:`, `mailto:` and `file:` are accepted.
    OpenUrl(String),
    /// Show a segment in the status bar. Sending the same id again replaces it.
    SetStatusSegment {
        id: String,
        text: String,
        color: Option<Rgb>,
    },
    /// Colour and icon of a tab. `None` leaves that part alone.
    DecorateTab {
        tab: TabId,
        color: Option<Rgb>,
        icon: Option<char>,
    },
    /// Add a command to the command palette.
    RegisterPaletteEntry { id: String, title: String },
    /// Bind a chord, such as `"ctrl+shift+k"`, to a callback the mod registered.
    RegisterKeybinding { chord: String, callback: String },
    /// Declare a setting the mod reads, so the settings screen can show it.
    RegisterSetting(SettingSchema),
}

/// A setting a mod declares: the key it is stored under, its label and its kind.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingSchema {
    pub key: String,
    pub label: String,
    pub kind: SettingKind,
}

/// The kind of a setting, with its default and limits.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingKind {
    Bool { default: bool },
    Int { default: i64, min: i64, max: i64 },
    Text { default: String, max_len: u32 },
}

/// A request whose content is not allowed: the field and the rule it broke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rejected {
    pub field: &'static str,
    pub rule: &'static str,
}

/// Why the host must not act on a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The content is not allowed, whatever the permissions.
    Invalid(Rejected),
    /// The mod was not granted the permission the request needs.
    Denied(Permission),
}

impl fmt::Display for Rejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` {}", self.field, self.rule)
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::Invalid(rejected) => write!(f, "invalid request: {rejected}"),
            Refusal::Denied(permission) => {
                write!(f, "permission `{}` was not granted", permission.name())
            }
        }
    }
}

impl Action {
    /// Validates the request, then checks that `granted` allows it.
    pub fn check(&self, granted: Permissions) -> Result<(), Refusal> {
        self.validate().map_err(Refusal::Invalid)?;
        match required(self) {
            Some(permission) if !granted.has(permission) => Err(Refusal::Denied(permission)),
            _ => Ok(()),
        }
    }

    /// Checks the content of the request, without looking at permissions.
    pub fn validate(&self) -> Result<(), Rejected> {
        match self {
            Action::RunAction(name) => ident("action", name, ID_MAX),
            Action::SendText { text, .. } => bounded("text", text, SEND_MAX),
            Action::OpenTab { profile, cwd } => {
                if let Some(profile) = profile {
                    plain("profile", profile, PROFILE_MAX)?;
                }
                match cwd {
                    Some(cwd) => plain("cwd", cwd, PATH_MAX),
                    None => Ok(()),
                }
            }
            Action::Split { .. } => Ok(()),
            Action::SetTitle { title, .. } => plain("title", title, TITLE_MAX),
            Action::Notify(text) => plain_nonempty("text", text, NOTIFY_MAX),
            Action::CopyText(text) => bounded("text", text, COPY_MAX),
            Action::OpenUrl(url) => url_ok(url),
            Action::SetStatusSegment { id, text, .. } => {
                ident("id", id, ID_MAX)?;
                plain("text", text, LABEL_MAX)
            }
            Action::DecorateTab { icon, .. } => match icon {
                Some(icon) if icon.is_control() => Err(rejected("icon", "is a control character")),
                _ => Ok(()),
            },
            Action::RegisterPaletteEntry { id, title } => {
                ident("id", id, ID_MAX)?;
                plain_nonempty("title", title, LABEL_MAX)
            }
            Action::RegisterKeybinding { chord, callback } => {
                chord_shape(chord)?;
                ident("callback", callback, ID_MAX)
            }
            Action::RegisterSetting(schema) => schema.validate(),
        }
    }
}

impl SettingSchema {
    /// Checks the key, the label and the limits of the kind.
    pub fn validate(&self) -> Result<(), Rejected> {
        ident("key", &self.key, ID_MAX)?;
        plain_nonempty("label", &self.label, LABEL_MAX)?;
        match &self.kind {
            SettingKind::Bool { .. } => Ok(()),
            SettingKind::Int { default, min, max } => {
                if min <= max && (min..=max).contains(&default) {
                    Ok(())
                } else {
                    Err(rejected("default", "must lie within min..=max"))
                }
            }
            SettingKind::Text { default, max_len } => {
                if *max_len > TEXT_SETTING_MAX {
                    return Err(rejected("max_len", "is too large"));
                }
                if default.len() > *max_len as usize {
                    return Err(rejected("default", "is longer than max_len"));
                }
                plain("default", default, TEXT_SETTING_MAX as usize)
            }
        }
    }
}

/// The permission an action needs, if it needs one.
fn required(action: &Action) -> Option<Permission> {
    match action {
        Action::RunAction(name) => GATED_ACTIONS
            .iter()
            .find(|(prefix, _)| name.starts_with(prefix))
            .map(|(_, permission)| *permission),
        Action::SendText { .. } | Action::OpenTab { .. } | Action::Split { .. } => {
            Some(Permission::Spawn)
        }
        Action::CopyText(_) => Some(Permission::Clipboard),
        Action::OpenUrl(url) if url_scheme(url).eq_ignore_ascii_case("file") => {
            Some(Permission::FsRead)
        }
        _ => None,
    }
}

/// Built-in actions that need a permission, matched by the start of their name.
const GATED_ACTIONS: [(&str, Permission); 4] = [
    ("new_tab", Permission::Spawn),
    ("split_", Permission::Spawn),
    ("copy", Permission::Clipboard),
    ("paste", Permission::Clipboard),
];

fn rejected(field: &'static str, rule: &'static str) -> Rejected {
    Rejected { field, rule }
}

/// A lowercase identifier: `a-z`, `0-9`, `_` and `-`.
fn ident(field: &'static str, value: &str, max: usize) -> Result<(), Rejected> {
    if value.is_empty() {
        return Err(rejected(field, "must not be empty"));
    }
    if value.len() > max {
        return Err(rejected(field, "is too long"));
    }
    let allowed = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-';
    if !value.bytes().all(allowed) {
        return Err(rejected(field, "may only contain a-z, 0-9, _ and -"));
    }
    Ok(())
}

/// Text of at most `max` bytes with no NUL. Control characters such as line breaks are allowed.
fn bounded(field: &'static str, value: &str, max: usize) -> Result<(), Rejected> {
    if value.len() > max {
        return Err(rejected(field, "is too long"));
    }
    if value.contains('\0') {
        return Err(rejected(field, "contains a NUL character"));
    }
    Ok(())
}

/// Text of at most `max` bytes with no control characters at all.
fn plain(field: &'static str, value: &str, max: usize) -> Result<(), Rejected> {
    if value.len() > max {
        return Err(rejected(field, "is too long"));
    }
    if value.chars().any(char::is_control) {
        return Err(rejected(field, "contains a control character"));
    }
    Ok(())
}

fn plain_nonempty(field: &'static str, value: &str, max: usize) -> Result<(), Rejected> {
    if value.is_empty() {
        return Err(rejected(field, "must not be empty"));
    }
    plain(field, value, max)
}

/// The scheme of a link: the text before the first `:`, or empty if there is none.
fn url_scheme(url: &str) -> &str {
    url.split_once(':').map_or("", |(scheme, _)| scheme)
}

fn url_ok(url: &str) -> Result<(), Rejected> {
    plain("url", url, URL_MAX)?;
    if url.contains(' ') {
        return Err(rejected("url", "contains a space"));
    }
    let scheme = url_scheme(url).to_ascii_lowercase();
    match scheme.as_str() {
        "http" | "https" | "mailto" | "file" => Ok(()),
        _ => Err(rejected(
            "url",
            "must start with http:, https:, mailto: or file:",
        )),
    }
}

/// Checks the shape of a chord: modifiers `ctrl`, `alt` and `shift` (each at most once),
/// then one key. Case does not matter. The host parses the chord itself.
fn chord_shape(chord: &str) -> Result<(), Rejected> {
    if chord.len() > CHORD_MAX {
        return Err(rejected("chord", "is too long"));
    }
    let lower = chord.to_ascii_lowercase();
    let mut pieces = lower.split('+').peekable();
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    while let Some(piece) = pieces.next() {
        if pieces.peek().is_none() {
            return if is_key_name(piece) {
                Ok(())
            } else {
                Err(rejected("chord", "ends in an unknown key"))
            };
        }
        let seen = match piece {
            "ctrl" => &mut ctrl,
            "alt" => &mut alt,
            "shift" => &mut shift,
            _ => return Err(rejected("chord", "has an unknown modifier")),
        };
        if *seen {
            return Err(rejected("chord", "repeats a modifier"));
        }
        *seen = true;
    }
    Err(rejected("chord", "ends in an unknown key"))
}

fn is_key_name(key: &str) -> bool {
    let named = matches!(
        key,
        "up" | "down"
            | "left"
            | "right"
            | "tab"
            | "enter"
            | "escape"
            | "space"
            | "backspace"
            | "home"
            | "end"
            | "pageup"
            | "pagedown"
            | "insert"
            | "delete"
            | "plus"
            | "minus"
            | "comma"
            | "period"
    );
    let function = key
        .strip_prefix('f')
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (1..=24).contains(&n));
    let single = key.len() == 1 && key.bytes().all(|b| b.is_ascii_alphanumeric());
    named || function || single
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none() -> Permissions {
        Permissions::default()
    }

    fn all() -> Permissions {
        Permission::ALL
            .into_iter()
            .fold(Permissions::default(), Permissions::with)
    }

    fn only(permission: Permission) -> Permissions {
        none().with(permission)
    }

    fn text_action(text: &str) -> Action {
        Action::Notify(text.to_string())
    }

    fn rejected_field(action: &Action) -> &'static str {
        match action.check(all()) {
            Err(Refusal::Invalid(rejected)) => rejected.field,
            other => panic!("expected an invalid request, got {other:?}"),
        }
    }

    #[test]
    fn permission_names_round_trip() {
        for permission in Permission::ALL {
            assert_eq!(Permission::from_name(permission.name()), Some(permission));
        }
        assert_eq!(Permission::from_name("net"), None);
        assert_eq!(Permission::from_name("Spawn"), None);
        assert_eq!(Permission::from_name(""), None);
    }

    #[test]
    fn granting_and_testing_permissions() {
        let granted = only(Permission::FsRead);
        assert!(granted.has(Permission::FsRead));
        assert!(!granted.has(Permission::Spawn));
        assert!(!none().has(Permission::Clipboard));
        assert!(all().has(Permission::Clipboard) && all().has(Permission::Spawn));
        assert_eq!(granted.with(Permission::FsRead), granted);
    }

    #[test]
    fn gated_requests_are_denied_without_their_permission() {
        let cases = [
            (
                Action::SendText {
                    pane: 1,
                    text: "ls\r".into(),
                },
                Permission::Spawn,
            ),
            (
                Action::OpenTab {
                    profile: None,
                    cwd: None,
                },
                Permission::Spawn,
            ),
            (Action::Split { vertical: true }, Permission::Spawn),
            (Action::CopyText("secret".into()), Permission::Clipboard),
            (
                Action::OpenUrl("file:///etc/hosts".into()),
                Permission::FsRead,
            ),
            (Action::RunAction("new_tab".into()), Permission::Spawn),
            (
                Action::RunAction("new_tab_profile_2".into()),
                Permission::Spawn,
            ),
            (
                Action::RunAction("split_vertical".into()),
                Permission::Spawn,
            ),
            (Action::RunAction("copy".into()), Permission::Clipboard),
            (
                Action::RunAction("copy_last_output".into()),
                Permission::Clipboard,
            ),
            (Action::RunAction("paste".into()), Permission::Clipboard),
        ];
        for (action, permission) in cases {
            assert!(!none().allows(&action), "{action:?} must be denied");
            assert_eq!(
                action.check(none()),
                Err(Refusal::Denied(permission)),
                "{action:?}"
            );
        }
    }

    #[test]
    fn gated_requests_are_allowed_with_their_permission() {
        let cases = [
            (
                Action::SendText {
                    pane: 1,
                    text: "ls\r".into(),
                },
                Permission::Spawn,
            ),
            (
                Action::OpenTab {
                    profile: Some("pwsh".into()),
                    cwd: Some("C:\\src".into()),
                },
                Permission::Spawn,
            ),
            (Action::Split { vertical: false }, Permission::Spawn),
            (Action::CopyText("hi".into()), Permission::Clipboard),
            (Action::OpenUrl("file:///tmp/x".into()), Permission::FsRead),
            (Action::RunAction("new_tab".into()), Permission::Spawn),
            (Action::RunAction("paste".into()), Permission::Clipboard),
        ];
        for (action, permission) in cases {
            assert!(only(permission).allows(&action), "{action:?}");
            assert_eq!(action.check(only(permission)), Ok(()), "{action:?}");
        }
    }

    #[test]
    fn a_permission_does_not_open_the_other_gates() {
        let spawn_only = only(Permission::Spawn);
        assert!(!spawn_only.allows(&Action::CopyText("x".into())));
        assert!(!spawn_only.allows(&Action::OpenUrl("file:///x".into())));
        assert!(!spawn_only.allows(&Action::RunAction("paste".into())));
        assert_eq!(
            Action::CopyText("x".into()).check(spawn_only),
            Err(Refusal::Denied(Permission::Clipboard))
        );
    }

    #[test]
    fn pane_text_is_a_permission_of_its_own() {
        let reader = only(Permission::PaneText);
        assert!(reader.has(Permission::PaneText));
        assert!(!reader.has(Permission::Spawn));
        // Reading text opens no other gate: typing and copying still need their own permissions.
        assert_eq!(
            Action::SendText {
                pane: 1,
                text: "x".into()
            }
            .check(reader),
            Err(Refusal::Denied(Permission::Spawn))
        );
        assert_eq!(
            Action::CopyText("x".into()).check(reader),
            Err(Refusal::Denied(Permission::Clipboard))
        );
    }

    #[test]
    fn ungated_requests_need_no_permission() {
        let free = [
            Action::SetTitle {
                tab: 3,
                title: "build".into(),
            },
            Action::Notify("done".into()),
            Action::OpenUrl("https://example.com".into()),
            Action::OpenUrl("mailto:someone@example.com".into()),
            Action::RunAction("toggle_zoom_pane".into()),
            Action::RunAction("select_tab_3".into()),
            Action::SetStatusSegment {
                id: "branch".into(),
                text: "main".into(),
                color: Some(Rgb { r: 1, g: 2, b: 3 }),
            },
            Action::DecorateTab {
                tab: 1,
                color: None,
                icon: Some('*'),
            },
            Action::RegisterPaletteEntry {
                id: "fmt".into(),
                title: "Format".into(),
            },
            Action::RegisterKeybinding {
                chord: "ctrl+shift+k".into(),
                callback: "on_key".into(),
            },
            Action::RegisterSetting(SettingSchema {
                key: "theme".into(),
                label: "Theme".into(),
                kind: SettingKind::Bool { default: true },
            }),
        ];
        for action in free {
            assert!(none().allows(&action), "{action:?}");
            assert_eq!(action.check(none()), Ok(()), "{action:?}");
        }
    }

    #[test]
    fn links_are_checked_by_scheme_and_case_does_not_matter() {
        assert_eq!(
            Action::OpenUrl("HTTPS://x.test".into()).check(none()),
            Ok(())
        );
        assert_eq!(
            Action::OpenUrl("FILE:///x".into()).check(none()),
            Err(Refusal::Denied(Permission::FsRead))
        );
        assert_eq!(
            rejected_field(&Action::OpenUrl("javascript:alert(1)".into())),
            "url"
        );
        assert_eq!(
            rejected_field(&Action::OpenUrl("data:text/html,x".into())),
            "url"
        );
        assert_eq!(
            rejected_field(&Action::OpenUrl("example.com".into())),
            "url"
        );
        assert_eq!(
            rejected_field(&Action::OpenUrl("https://a b".into())),
            "url"
        );
        assert_eq!(
            rejected_field(&Action::OpenUrl("https://a\nb".into())),
            "url"
        );
        assert_eq!(rejected_field(&Action::OpenUrl(String::new())), "url");
        let long = format!("https://x.test/{}", "a".repeat(URL_MAX));
        assert_eq!(rejected_field(&Action::OpenUrl(long)), "url");
    }

    #[test]
    fn invalid_requests_are_refused_even_with_every_permission() {
        let bad = [
            Action::RunAction("New Tab".into()),
            Action::RunAction(String::new()),
            Action::RunAction("x".repeat(ID_MAX + 1)),
            Action::SendText {
                pane: 1,
                text: "a\0b".into(),
            },
            Action::CopyText("x".repeat(COPY_MAX + 1)),
            Action::OpenTab {
                profile: Some("bad\nname".into()),
                cwd: None,
            },
            Action::OpenTab {
                profile: None,
                cwd: Some("c\u{7}".into()),
            },
            Action::SetTitle {
                tab: 1,
                title: "\u{1b}[31m".into(),
            },
            Action::Notify(String::new()),
            Action::Notify("x".repeat(NOTIFY_MAX + 1)),
            Action::SetStatusSegment {
                id: "Branch".into(),
                text: "ok".into(),
                color: None,
            },
            Action::SetStatusSegment {
                id: "ok".into(),
                text: "tab\u{0}".into(),
                color: None,
            },
            Action::DecorateTab {
                tab: 1,
                color: None,
                icon: Some('\u{7f}'),
            },
            Action::RegisterPaletteEntry {
                id: "fmt".into(),
                title: String::new(),
            },
            Action::RegisterKeybinding {
                chord: "ctrl+ctrl+t".into(),
                callback: "cb".into(),
            },
            Action::RegisterKeybinding {
                chord: "hyper+t".into(),
                callback: "cb".into(),
            },
            Action::RegisterKeybinding {
                chord: "ctrl+".into(),
                callback: "cb".into(),
            },
            Action::RegisterKeybinding {
                chord: "ctrl+shift+f25".into(),
                callback: "cb".into(),
            },
            Action::RegisterKeybinding {
                chord: String::new(),
                callback: "cb".into(),
            },
            Action::RegisterKeybinding {
                chord: "ctrl+t".into(),
                callback: "Bad Name".into(),
            },
        ];
        for action in bad {
            assert!(
                matches!(action.check(all()), Err(Refusal::Invalid(_))),
                "{action:?} must be invalid"
            );
        }
    }

    #[test]
    fn length_limits_are_inclusive() {
        assert_eq!(text_action(&"x".repeat(NOTIFY_MAX)).validate(), Ok(()));
        assert_eq!(
            text_action(&"x".repeat(NOTIFY_MAX + 1)).validate(),
            Err(rejected("text", "is too long"))
        );
        let copy = Action::CopyText("x".repeat(COPY_MAX));
        assert_eq!(copy.validate(), Ok(()));
        let send = Action::SendText {
            pane: 0,
            text: "x".repeat(SEND_MAX),
        };
        assert_eq!(send.validate(), Ok(()));
    }

    #[test]
    fn text_sent_or_copied_may_hold_line_breaks() {
        let multi = "one\ntwo\r\n\tthree";
        assert_eq!(Action::CopyText(multi.into()).validate(), Ok(()));
        let send = Action::SendText {
            pane: 2,
            text: multi.into(),
        };
        assert_eq!(send.validate(), Ok(()));
        assert_eq!(
            text_action("one\ntwo").validate(),
            Err(rejected("text", "contains a control character"))
        );
    }

    #[test]
    fn rejection_messages_name_the_field() {
        assert_eq!(
            Action::RunAction("Bad".into()).validate(),
            Err(rejected("action", "may only contain a-z, 0-9, _ and -"))
        );
        assert_eq!(
            Action::Notify(String::new()).validate(),
            Err(rejected("text", "must not be empty"))
        );
        let rejected = rejected("url", "contains a space");
        assert_eq!(rejected.to_string(), "`url` contains a space");
        assert_eq!(
            Refusal::Denied(Permission::Spawn).to_string(),
            "permission `spawn` was not granted"
        );
        assert_eq!(
            Refusal::Invalid(rejected).to_string(),
            "invalid request: `url` contains a space"
        );
    }

    #[test]
    fn chords_accept_any_case_and_named_keys() {
        for chord in [
            "Ctrl+Shift+T",
            "alt+f12",
            "shift+pageup",
            "ctrl+plus",
            "f1",
            "ctrl+0",
        ] {
            let action = Action::RegisterKeybinding {
                chord: chord.into(),
                callback: "cb".into(),
            };
            assert_eq!(action.validate(), Ok(()), "{chord}");
        }
    }

    #[test]
    fn setting_schemas_are_checked() {
        let schema = |kind| SettingSchema {
            key: "size".into(),
            label: "Size".into(),
            kind,
        };
        assert_eq!(
            schema(SettingKind::Int {
                default: 5,
                min: 1,
                max: 10
            })
            .validate(),
            Ok(())
        );
        assert_eq!(
            schema(SettingKind::Int {
                default: 11,
                min: 1,
                max: 10
            })
            .validate(),
            Err(rejected("default", "must lie within min..=max"))
        );
        assert_eq!(
            schema(SettingKind::Int {
                default: 5,
                min: 10,
                max: 1
            })
            .validate(),
            Err(rejected("default", "must lie within min..=max"))
        );
        assert_eq!(
            schema(SettingKind::Text {
                default: "abcd".into(),
                max_len: 3
            })
            .validate(),
            Err(rejected("default", "is longer than max_len"))
        );
        assert_eq!(
            schema(SettingKind::Text {
                default: String::new(),
                max_len: TEXT_SETTING_MAX + 1
            })
            .validate(),
            Err(rejected("max_len", "is too large"))
        );
        assert_eq!(
            schema(SettingKind::Text {
                default: "ok".into(),
                max_len: 2
            })
            .validate(),
            Ok(())
        );
        let bad_key = SettingSchema {
            key: "Size".into(),
            label: "Size".into(),
            kind: SettingKind::Bool { default: false },
        };
        assert_eq!(
            bad_key.validate(),
            Err(rejected("key", "may only contain a-z, 0-9, _ and -"))
        );
        let no_label = SettingSchema {
            key: "size".into(),
            label: String::new(),
            kind: SettingKind::Bool { default: false },
        };
        assert_eq!(
            no_label.validate(),
            Err(rejected("label", "must not be empty"))
        );
    }

    #[test]
    fn a_set_action_is_checked_through_the_setting_schema() {
        let action = Action::RegisterSetting(SettingSchema {
            key: "size".into(),
            label: "Size".into(),
            kind: SettingKind::Int {
                default: 99,
                min: 0,
                max: 10,
            },
        });
        assert_eq!(rejected_field(&action), "default");
    }
}
