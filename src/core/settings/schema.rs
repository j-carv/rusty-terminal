//! The settings schema: every key `config.rs` understands, with its type, default, English
//! label and description. The TUI is driven entirely by this table; `tests/settings_sync.rs`
//! checks that it agrees with `config.rs` and `config.example.ini`.
//!
//! Values travel as *plain text* (unquoted, unescaped, canonical): `12`, `true`, `block`,
//! `#e8743b`, `Cascadia Mono`. [`Setting::literal`] turns plain text into what is written to the
//! INI file, and [`Setting::validate`] checks and canonicalises user input.

use super::chords::parse_chord;
use crate::core::config::{KeyChord, Rgb};

/// Sidebar category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    /// Theme and the main colours.
    Theme,
    /// The 16 ANSI colours.
    Palette,
    /// Font family and size.
    Font,
    /// Cursor shape and blinking.
    Cursor,
    /// Initial window size and padding.
    Window,
    /// Scrollback history.
    Scrollback,
    /// Mouse behaviour.
    Mouse,
    /// Clipboard integration.
    Clipboard,
    /// Key bindings.
    Keys,
    /// Shell program.
    Shell,
    /// The `[profile.<name>]` sections: a page of its own, not a list of settings.
    Profiles,
}

impl Category {
    /// Every category, in sidebar order.
    pub const ALL: [Category; 11] = [
        Category::Theme,
        Category::Palette,
        Category::Font,
        Category::Cursor,
        Category::Window,
        Category::Scrollback,
        Category::Mouse,
        Category::Clipboard,
        Category::Keys,
        Category::Shell,
        Category::Profiles,
    ];

    /// Display name.
    pub fn label(self) -> &'static str {
        match self {
            Category::Theme => "Theme & colors",
            Category::Palette => "ANSI palette",
            Category::Font => "Font",
            Category::Cursor => "Cursor",
            Category::Window => "Window",
            Category::Scrollback => "Scrolling",
            Category::Mouse => "Mouse & selection",
            Category::Clipboard => "Clipboard",
            Category::Keys => "Shortcuts",
            Category::Shell => "Shell",
            Category::Profiles => "Profiles",
        }
    }

    /// One-cell glyph shown next to the name.
    pub fn glyph(self) -> char {
        match self {
            Category::Theme => '◐',
            Category::Palette => '▦',
            Category::Font => 'A',
            Category::Cursor => '▮',
            Category::Window => '▢',
            Category::Scrollback => '↕',
            Category::Mouse => '↗',
            Category::Clipboard => '▣',
            Category::Keys => '◇',
            Category::Shell => '›',
            Category::Profiles => '≡',
        }
    }

    /// The settings of this category, in display order.
    pub fn settings(self) -> impl Iterator<Item = &'static Setting> {
        SETTINGS.iter().filter(move |s| s.category == self)
    }
}

/// When a change takes effect in a running terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Apply {
    /// On the next hot reload of the file.
    Live,
    /// Only in terminals opened afterwards.
    NewWindow,
    /// Only in tabs opened afterwards.
    NewTab,
    /// Only in panes opened afterwards.
    NewPane,
}

impl Apply {
    /// Short phrase, for "Applies ...".
    pub fn label(self) -> &'static str {
        match self {
            Apply::Live => "now",
            Apply::NewWindow => "on next launch",
            Apply::NewTab => "in new tabs",
            Apply::NewPane => "in new panes",
        }
    }
}

/// The type of a setting, with the data its control needs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// `true` / `false`.
    Bool,
    /// Integer slider.
    Int {
        min: i64,
        max: i64,
        step: i64,
        big: i64,
        unit: &'static str,
    },
    /// Decimal slider.
    Float {
        min: f64,
        max: f64,
        step: f64,
        big: f64,
        unit: &'static str,
    },
    /// One of a few words: `(value, label)`.
    Choice(&'static [(&'static str, &'static str)]),
    /// `#rrggbb`.
    Color,
    /// Name of a colour theme.
    Theme,
    /// Font family: suggestions plus free text.
    Font,
    /// A key chord bound to the action; the setting key is the chord itself.
    Chord { action: &'static str },
    /// Free text (a command line, a path).
    Text,
}

/// One setting. For [`Kind::Chord`] the `key` is empty (the chord is the key) and `default` holds
/// the default chords separated by spaces, or is empty when the action has none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setting {
    pub section: &'static str,
    pub key: &'static str,
    pub kind: Kind,
    /// Default value as plain text.
    pub default: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub category: Category,
    pub apply: Apply,
}

/// Cursor shapes.
pub const CURSOR_STYLES: &[(&str, &str)] = &[
    ("block", "Block"),
    ("bar", "Bar"),
    ("underline", "Underline"),
];

/// The two embedded window icons.
pub const ICONS: &[(&str, &str)] = &[("rusted", "Rusted iron"), ("forged", "Forged iron")];

/// The values of `[window] settings_ui`.
pub const SETTINGS_UI: &[(&str, &str)] =
    &[("modal", "Panel in the window"), ("window", "Own window")];

/// The values of `[window] quake_monitor`.
pub const QUAKE_MONITORS: &[(&str, &str)] = &[
    ("primary", "Main screen"),
    ("pointer", "Screen of the mouse"),
];

/// Header wordmark of `rusty-config`: `[graphics] logo`.
pub const LOGOS: &[(&str, &str)] = &[("auto", "Auto"), ("image", "Image"), ("text", "Text")];

/// How the text is smoothed.
pub const ANTIALIAS: &[(&str, &str)] = &[
    ("grayscale", "Grayscale"),
    ("cleartype", "ClearType"),
    ("none", "None"),
];

/// What a right click does.
pub const RIGHT_CLICK: &[(&str, &str)] = &[
    ("menu", "Menu"),
    ("copy_or_paste", "Copy or paste"),
    ("paste", "Paste"),
    ("none", "Nothing"),
];

/// Monospace families offered by the font picker.
pub const FONT_SUGGESTIONS: &[&str] = &[
    "Cascadia Mono",
    "Cascadia Code",
    "Consolas",
    "Courier New",
    "Lucida Console",
    "JetBrains Mono",
    "Fira Code",
    "Source Code Pro",
    "Hack",
    "Iosevka",
    "IBM Plex Mono",
    "Roboto Mono",
    "Ubuntu Mono",
    "DejaVu Sans Mono",
    "Victor Mono",
    "Inconsolata",
];

#[allow(clippy::too_many_arguments)]
const fn setting(
    section: &'static str,
    key: &'static str,
    kind: Kind,
    default: &'static str,
    label: &'static str,
    help: &'static str,
    category: Category,
    apply: Apply,
) -> Setting {
    Setting {
        section,
        key,
        kind,
        default,
        label,
        help,
        category,
        apply,
    }
}

const fn color(
    key: &'static str,
    default: &'static str,
    label: &'static str,
    help: &'static str,
    category: Category,
) -> Setting {
    setting(
        "colors",
        key,
        Kind::Color,
        default,
        label,
        help,
        category,
        Apply::Live,
    )
}

const fn palette(key: &'static str, default: &'static str, label: &'static str) -> Setting {
    color(
        key,
        default,
        label,
        "ANSI color. Overrides the theme.",
        Category::Palette,
    )
}

const fn chord(
    action: &'static str,
    default: &'static str,
    label: &'static str,
    help: &'static str,
) -> Setting {
    setting(
        "keys",
        "",
        Kind::Chord { action },
        default,
        label,
        help,
        Category::Keys,
        Apply::Live,
    )
}

/// Every setting, grouped by category in display order.
pub static SETTINGS: &[Setting] = &[
    setting(
        "colors",
        "theme",
        Kind::Theme,
        "rusty-dark",
        "Theme",
        "Color scheme, with live preview.",
        Category::Theme,
        Apply::Live,
    ),
    color(
        "foreground",
        "#d7dae0",
        "Text",
        "Default text color. Overrides the theme.",
        Category::Theme,
    ),
    color(
        "background",
        "#16181d",
        "Background",
        "Terminal background. Overrides the theme.",
        Category::Theme,
    ),
    color(
        "cursor",
        "#e8743b",
        "Cursor color",
        "Color of the text cursor. Overrides the theme.",
        Category::Theme,
    ),
    color(
        "selection",
        "#5f3828",
        "Selection color",
        "Selected text background. Overrides the theme.",
        Category::Theme,
    ),
    palette("palette0", "#262a33", "0 · Black"),
    palette("palette1", "#e5646e", "1 · Red"),
    palette("palette2", "#7fc26b", "2 · Green"),
    palette("palette3", "#e0b15a", "3 · Yellow"),
    palette("palette4", "#5b9ee8", "4 · Blue"),
    palette("palette5", "#b887e0", "5 · Magenta"),
    palette("palette6", "#4fbfc7", "6 · Cyan"),
    palette("palette7", "#c5cad3", "7 · White"),
    palette("palette8", "#636b7d", "8 · Bright black"),
    palette("palette9", "#f2858d", "9 · Bright red"),
    palette("palette10", "#9ad883", "10 · Bright green"),
    palette("palette11", "#ebc878", "11 · Bright yellow"),
    palette("palette12", "#7cb6f2", "12 · Bright blue"),
    palette("palette13", "#cda2ee", "13 · Bright magenta"),
    palette("palette14", "#6fd3da", "14 · Bright cyan"),
    palette("palette15", "#f2f4f8", "15 · Bright white"),
    setting(
        "font",
        "family",
        Kind::Font,
        "Cascadia Mono",
        "Family",
        "Preferred font; the fallback is used if it is missing.",
        Category::Font,
        Apply::Live,
    ),
    setting(
        "font",
        "fallback",
        Kind::Font,
        "Cascadia Code, Consolas",
        "Fallback",
        "Comma separated; used when the preferred font is missing, and first for characters it lacks.",
        Category::Font,
        Apply::Live,
    ),
    setting(
        "font",
        "size",
        Kind::Float {
            min: 4.0,
            max: 100.0,
            step: 0.5,
            big: 2.0,
            unit: "pt",
        },
        "12",
        "Size",
        "Text size in points (4 to 100).",
        Category::Font,
        Apply::Live,
    ),
    setting(
        "font",
        "builtin_glyphs",
        Kind::Bool,
        "true",
        "Built-in glyphs",
        "Draw box, block and Powerline symbols itself so lines join with any font.",
        Category::Font,
        Apply::Live,
    ),
    setting(
        "font",
        "antialias",
        Kind::Choice(ANTIALIAS),
        "grayscale",
        "Smoothing",
        "Grayscale smooths curves and diagonals; ClearType is sharper but shows steps on them.",
        Category::Font,
        Apply::Live,
    ),
    setting(
        "cursor",
        "style",
        Kind::Choice(CURSOR_STYLES),
        "block",
        "Shape",
        "Block, vertical bar or underline.",
        Category::Cursor,
        Apply::Live,
    ),
    setting(
        "cursor",
        "blink",
        Kind::Bool,
        "true",
        "Blink",
        "Whether the cursor blinks.",
        Category::Cursor,
        Apply::Live,
    ),
    setting(
        "window",
        "cols",
        Kind::Int {
            min: 10,
            max: 1000,
            step: 1,
            big: 10,
            unit: "cols",
        },
        "120",
        "Columns",
        "Initial window width in columns (10 to 1000).",
        Category::Window,
        Apply::NewWindow,
    ),
    setting(
        "window",
        "rows",
        Kind::Int {
            min: 2,
            max: 500,
            step: 1,
            big: 5,
            unit: "rows",
        },
        "30",
        "Rows",
        "Initial window height in rows (2 to 500).",
        Category::Window,
        Apply::NewWindow,
    ),
    setting(
        "window",
        "padding",
        Kind::Int {
            min: 0,
            max: 100,
            step: 1,
            big: 4,
            unit: "px",
        },
        "8",
        "Padding",
        "Space between the window edge and the text, in pixels.",
        Category::Window,
        Apply::Live,
    ),
    setting(
        "window",
        "icon",
        Kind::Choice(ICONS),
        "rusted",
        "Icon",
        "Window and taskbar icon.",
        Category::Window,
        Apply::Live,
    ),
    setting(
        "window",
        "settings_ui",
        Kind::Choice(SETTINGS_UI),
        "modal",
        "Settings",
        "Where Ctrl+, opens the settings: a panel inside this window, or a window of their own.",
        Category::Window,
        Apply::Live,
    ),
    setting(
        "window",
        "quake_height",
        Kind::Int {
            min: 20,
            max: 100,
            step: 5,
            big: 10,
            unit: "%",
        },
        "50",
        "Quake height",
        "Height the window takes when the global key (Shortcuts) drops it from the top of the screen.",
        Category::Window,
        Apply::Live,
    ),
    setting(
        "window",
        "quake_width",
        Kind::Int {
            min: 30,
            max: 100,
            step: 5,
            big: 10,
            unit: "%",
        },
        "100",
        "Quake width",
        "Width the window takes when the global key drops it, centred on the screen.",
        Category::Window,
        Apply::Live,
    ),
    setting(
        "window",
        "quake_monitor",
        Kind::Choice(QUAKE_MONITORS),
        "primary",
        "Quake screen",
        "Screen the global key drops the window on.",
        Category::Window,
        Apply::Live,
    ),
    setting(
        "scrollback",
        "lines",
        Kind::Int {
            min: 0,
            max: 1_000_000,
            step: 1000,
            big: 10_000,
            unit: "lines",
        },
        "10000",
        "History",
        "Lines kept above the screen. 0 turns history off.",
        Category::Scrollback,
        Apply::NewTab,
    ),
    setting(
        "mouse",
        "alternate_scroll",
        Kind::Bool,
        "true",
        "Alternate scroll",
        "Full-screen apps without mouse support get arrow keys from the wheel.",
        Category::Mouse,
        Apply::Live,
    ),
    setting(
        "mouse",
        "right_click",
        Kind::Choice(RIGHT_CLICK),
        "menu",
        "Right click",
        "What it does when the program does not use the mouse.",
        Category::Mouse,
        Apply::Live,
    ),
    setting(
        "clipboard",
        "smart_ctrl_c",
        Kind::Bool,
        "true",
        "Smart Ctrl+C",
        "Copies the selection when there is one, otherwise interrupts.",
        Category::Clipboard,
        Apply::Live,
    ),
    setting(
        "clipboard",
        "ctrl_v_paste",
        Kind::Bool,
        "true",
        "Ctrl+V pastes",
        "Pastes instead of sending Ctrl+V to the program.",
        Category::Clipboard,
        Apply::Live,
    ),
    setting(
        "clipboard",
        "safe_paste",
        Kind::Bool,
        "true",
        "Safe paste",
        "Asks before pasting several lines; one line waits for Enter.",
        Category::Clipboard,
        Apply::Live,
    ),
    setting(
        "clipboard",
        "osc52_write",
        Kind::Bool,
        "true",
        "Programs can write",
        "Lets programs set the clipboard (OSC 52).",
        Category::Clipboard,
        Apply::Live,
    ),
    setting(
        "clipboard",
        "osc52_read",
        Kind::Bool,
        "false",
        "Programs can read",
        "Lets programs read the clipboard (OSC 52). Off is safer.",
        Category::Clipboard,
        Apply::Live,
    ),
    setting(
        "clipboard",
        "osc52_max_bytes",
        Kind::Int {
            min: 1,
            max: 16_777_216,
            step: 10_000,
            big: 1_000_000,
            unit: "bytes",
        },
        "1000000",
        "Max OSC 52 size",
        "Largest clipboard text accepted through OSC 52.",
        Category::Clipboard,
        Apply::Live,
    ),
    chord(
        "new_tab",
        "ctrl+shift+t",
        "New tab",
        "Opens a new tab with the configured shell.",
    ),
    chord("close_tab", "", "Close tab", "Closes the active tab."),
    chord(
        "close_pane",
        "ctrl+shift+w",
        "Close pane",
        "Closes the focused pane (and the tab if it is the last).",
    ),
    chord(
        "next_tab",
        "ctrl+tab",
        "Next tab",
        "Activates the next tab.",
    ),
    chord(
        "prev_tab",
        "ctrl+shift+tab",
        "Previous tab",
        "Activates the previous tab.",
    ),
    chord(
        "move_tab_left",
        "ctrl+shift+pageup",
        "Move tab left",
        "Swaps the active tab with the one on its left.",
    ),
    chord(
        "move_tab_right",
        "ctrl+shift+pagedown",
        "Move tab right",
        "Swaps the active tab with the one on its right.",
    ),
    chord(
        "select_tab_1",
        "ctrl+alt+1",
        "Go to tab 1",
        "Activates the first tab.",
    ),
    chord(
        "select_tab_2",
        "ctrl+alt+2",
        "Go to tab 2",
        "Activates the second tab.",
    ),
    chord(
        "select_tab_3",
        "ctrl+alt+3",
        "Go to tab 3",
        "Activates the third tab.",
    ),
    chord(
        "select_tab_4",
        "ctrl+alt+4",
        "Go to tab 4",
        "Activates the fourth tab.",
    ),
    chord(
        "select_tab_5",
        "ctrl+alt+5",
        "Go to tab 5",
        "Activates the fifth tab.",
    ),
    chord(
        "select_tab_6",
        "ctrl+alt+6",
        "Go to tab 6",
        "Activates the sixth tab.",
    ),
    chord(
        "select_tab_7",
        "ctrl+alt+7",
        "Go to tab 7",
        "Activates the seventh tab.",
    ),
    chord(
        "select_tab_8",
        "ctrl+alt+8",
        "Go to tab 8",
        "Activates the eighth tab.",
    ),
    chord(
        "select_tab_9",
        "ctrl+alt+9",
        "Go to last tab",
        "Activates the last tab, however many there are.",
    ),
    chord(
        "new_tab_profile_1",
        "ctrl+shift+1",
        "New tab, profile 1",
        "Opens a tab with the first profile of the + menu.",
    ),
    chord(
        "new_tab_profile_2",
        "ctrl+shift+2",
        "New tab, profile 2",
        "Opens a tab with the second profile of the + menu.",
    ),
    chord(
        "new_tab_profile_3",
        "ctrl+shift+3",
        "New tab, profile 3",
        "Opens a tab with the third profile of the + menu.",
    ),
    chord(
        "new_tab_profile_4",
        "ctrl+shift+4",
        "New tab, profile 4",
        "Opens a tab with the fourth profile of the + menu.",
    ),
    chord(
        "new_tab_profile_5",
        "ctrl+shift+5",
        "New tab, profile 5",
        "Opens a tab with the fifth profile of the + menu.",
    ),
    chord(
        "new_tab_profile_6",
        "ctrl+shift+6",
        "New tab, profile 6",
        "Opens a tab with the sixth profile of the + menu.",
    ),
    chord(
        "new_tab_profile_7",
        "ctrl+shift+7",
        "New tab, profile 7",
        "Opens a tab with the seventh profile of the + menu.",
    ),
    chord(
        "new_tab_profile_8",
        "ctrl+shift+8",
        "New tab, profile 8",
        "Opens a tab with the eighth profile of the + menu.",
    ),
    chord(
        "new_tab_profile_9",
        "ctrl+shift+9",
        "New tab, profile 9",
        "Opens a tab with the ninth profile of the + menu.",
    ),
    chord(
        "split_vertical",
        "alt+shift+plus",
        "Split side by side",
        "Splits the pane with a vertical divider.",
    ),
    chord(
        "split_horizontal",
        "alt+shift+minus",
        "Split stacked",
        "Splits the pane with a horizontal divider.",
    ),
    chord(
        "focus_left",
        "alt+left",
        "Focus left",
        "Moves focus to the pane on the left.",
    ),
    chord(
        "focus_right",
        "alt+right",
        "Focus right",
        "Moves focus to the pane on the right.",
    ),
    chord(
        "focus_up",
        "alt+up",
        "Focus up",
        "Moves focus to the pane above.",
    ),
    chord(
        "focus_down",
        "alt+down",
        "Focus down",
        "Moves focus to the pane below.",
    ),
    chord(
        "resize_left",
        "alt+shift+left",
        "Resize left",
        "Moves the focused pane edge to the left.",
    ),
    chord(
        "resize_right",
        "alt+shift+right",
        "Resize right",
        "Moves the focused pane edge to the right.",
    ),
    chord(
        "resize_up",
        "alt+shift+up",
        "Resize up",
        "Moves the focused pane edge up.",
    ),
    chord(
        "resize_down",
        "alt+shift+down",
        "Resize down",
        "Moves the focused pane edge down.",
    ),
    chord(
        "toggle_zoom_pane",
        "alt+shift+z",
        "Zoom pane",
        "Makes the focused pane fill the tab, or shows all the panes again.",
    ),
    chord(
        "copy",
        "ctrl+shift+c ctrl+insert",
        "Copy",
        "Copies the selection to the clipboard.",
    ),
    chord(
        "paste",
        "ctrl+shift+v shift+insert",
        "Paste",
        "Pastes the clipboard.",
    ),
    chord("search", "ctrl+shift+f", "Search", "Opens the search box."),
    chord(
        "open_settings",
        "ctrl+comma",
        "Open settings",
        "Opens the settings window.",
    ),
    chord(
        "command_palette",
        "ctrl+shift+p",
        "Command palette",
        "Lists every command, tab and profile by name, with its key.",
    ),
    chord(
        "toggle_quake",
        "",
        "Quake: show or hide",
        "A global key: from any program, drops this window from the top of the screen, or hides it. Size and screen: Window.",
    ),
    chord(
        "font_increase",
        "ctrl+plus",
        "Increase font",
        "Makes the text larger.",
    ),
    chord(
        "font_decrease",
        "ctrl+minus",
        "Decrease font",
        "Makes the text smaller.",
    ),
    chord(
        "font_reset",
        "ctrl+0",
        "Reset font size",
        "Back to the configured font size.",
    ),
    chord(
        "scroll_page_up",
        "shift+pageup",
        "Scroll page up",
        "Shows the previous page of history.",
    ),
    chord(
        "scroll_page_down",
        "shift+pagedown",
        "Scroll page down",
        "Shows the next page of history.",
    ),
    chord(
        "scroll_to_top",
        "ctrl+shift+home",
        "Scroll to top",
        "Jumps to the oldest line.",
    ),
    chord(
        "scroll_to_bottom",
        "ctrl+shift+end",
        "Scroll to bottom",
        "Back to the live screen.",
    ),
    chord(
        "scroll_to_prev_prompt",
        "ctrl+shift+up",
        "Previous prompt",
        "Jumps to the previous shell prompt.",
    ),
    chord(
        "scroll_to_next_prompt",
        "ctrl+shift+down",
        "Next prompt",
        "Jumps to the next shell prompt, then back to the live screen.",
    ),
    chord(
        "select_last_output",
        "",
        "Select last output",
        "Selects the output of the last command.",
    ),
    chord(
        "copy_last_output",
        "ctrl+shift+o",
        "Copy last output",
        "Copies the output of the last command.",
    ),
    setting(
        "shell",
        "program",
        Kind::Text,
        "auto",
        "Program",
        "Shell command line, or auto: pwsh, then powershell, then cmd.",
        Category::Shell,
        Apply::NewTab,
    ),
    setting(
        "shell",
        "unix_tools",
        Kind::Bool,
        "true",
        "Unix commands",
        "Puts ls, grep, cat... in front of the PATH of new tabs.",
        Category::Shell,
        Apply::NewTab,
    ),
    setting(
        "shell",
        "unix_aliases",
        Kind::Bool,
        "true",
        "Unix aliases",
        "PowerShell: drops the aliases that hide those commands.",
        Category::Shell,
        Apply::NewTab,
    ),
    setting(
        "shell",
        "rusty_prompt",
        Kind::Bool,
        "false",
        "Rusty prompt",
        "PowerShell: loads the Rusty prompt and shell integration.",
        Category::Shell,
        Apply::NewTab,
    ),
    setting(
        "shell",
        "suggestions",
        Kind::Bool,
        "true",
        "Command suggestions",
        "While you type, lists the commands you already used that look like it. Down/Up choose, Tab accepts, Enter runs. Needs the Rusty prompt.",
        Category::Shell,
        Apply::Live,
    ),
    setting(
        "shell_integration",
        "marks",
        Kind::Bool,
        "true",
        "Command marks",
        "Ticks on the scrollbar for finished commands, red when they failed.",
        Category::Shell,
        Apply::Live,
    ),
    setting(
        "shell_integration",
        "notify_after_secs",
        Kind::Int {
            min: 0,
            max: 86_400,
            step: 1,
            big: 10,
            unit: "s",
        },
        "10",
        "Long command alert",
        "Flashes the taskbar when a command that long ends out of sight. 0 is off.",
        Category::Shell,
        Apply::Live,
    ),
    setting(
        "shell_integration",
        "editor",
        Kind::Text,
        "",
        "Editor command",
        "Ctrl+click on file:line:col runs it. {path}, {line}, {col} are filled in.",
        Category::Shell,
        Apply::Live,
    ),
    setting(
        "graphics",
        "enabled",
        Kind::Bool,
        "true",
        "Inline images",
        "Programs can show pictures (kitty graphics protocol and sixel).",
        Category::Window,
        Apply::Live,
    ),
    setting(
        "graphics",
        "memory_mb",
        Kind::Int {
            min: 4,
            max: 256,
            step: 1,
            big: 16,
            unit: "MB",
        },
        "32",
        "Image memory",
        "Decoded pixels kept per terminal. The oldest pictures go first.",
        Category::Window,
        Apply::Live,
    ),
    setting(
        "mods",
        "enabled",
        Kind::Text,
        "",
        "Mods",
        "Mod folder names, separated by commas. Empty runs none.",
        Category::Shell,
        Apply::Live,
    ),
    setting(
        "graphics",
        "logo",
        Kind::Choice(LOGOS),
        "auto",
        "Header logo",
        "Auto picks the picture when the terminal supports images. Image forces it, text never.",
        Category::Window,
        Apply::Live,
    ),
];

impl Setting {
    /// True for the key-binding rows.
    pub fn is_chord(&self) -> bool {
        matches!(self.kind, Kind::Chord { .. })
    }

    /// The default chords of a key-binding row (none for actions without a default).
    pub fn default_chords(&self) -> Vec<KeyChord> {
        if !self.is_chord() {
            return Vec::new();
        }
        self.default
            .split_whitespace()
            .filter_map(parse_chord)
            .collect()
    }

    /// The action name of a key-binding row.
    pub fn action(&self) -> Option<&'static str> {
        match self.kind {
            Kind::Chord { action } => Some(action),
            _ => None,
        }
    }

    /// `[section] key`, as shown in the details card.
    pub fn path(&self) -> String {
        match self.action() {
            Some(action) => format!("[keys] ... = {action}"),
            None => format!("[{}] {}", self.section, self.key),
        }
    }

    /// Looks a setting up by file location. Key-binding rows are not found this way.
    pub fn find(section: &str, key: &str) -> Option<&'static Setting> {
        SETTINGS
            .iter()
            .find(|s| !s.is_chord() && s.section == section && s.key == key)
    }

    /// The text written to the file for `plain`: quoted for text-like kinds, bare otherwise.
    pub fn literal(&self, plain: &str) -> String {
        match self.kind {
            Kind::Font | Kind::Text | Kind::Theme => quote(plain),
            _ => plain.to_string(),
        }
    }

    /// Checks `input` against the kind and returns the canonical plain text, or an English
    /// message for the user.
    pub fn validate(&self, input: &str) -> Result<String, String> {
        let input = input.trim();
        match self.kind {
            Kind::Bool => match input {
                "true" | "false" => Ok(input.to_string()),
                _ => Err("use on or off".into()),
            },
            Kind::Int { min, max, .. } => validate_int(input, min, max),
            Kind::Float { min, max, .. } => validate_float(input, min, max),
            Kind::Choice(options) => options
                .iter()
                .find(|(value, _)| *value == input)
                .map(|(value, _)| value.to_string())
                .ok_or_else(|| "unknown option".to_string()),
            Kind::Color => parse_hex(input)
                .map(hex)
                .ok_or_else(|| "use the format #rrggbb".to_string()),
            Kind::Theme | Kind::Font | Kind::Text => {
                if input.is_empty() && !self.default.is_empty() {
                    Err("the value cannot be empty".into())
                } else if input.contains(['\n', '\r']) {
                    Err("the value cannot contain a line break".into())
                } else {
                    Ok(input.to_string())
                }
            }
            Kind::Chord { .. } => Ok(input.to_string()),
        }
    }

    /// Human text for a plain value: `12 pt`, `on`, `Block`, `#e8743b`.
    pub fn display(&self, plain: &str) -> String {
        match self.kind {
            Kind::Bool => if plain == "true" { "on" } else { "off" }.to_string(),
            Kind::Int { unit, .. } | Kind::Float { unit, .. } => format!("{plain} {unit}"),
            Kind::Choice(options) => options
                .iter()
                .find(|(value, _)| *value == plain)
                .map_or(plain, |(_, label)| label)
                .to_string(),
            _ => plain.to_string(),
        }
    }
}

fn validate_int(input: &str, min: i64, max: i64) -> Result<String, String> {
    let digits = input.replace(['_', ' '], "");
    let n: i64 = digits
        .parse()
        .map_err(|_| "enter a whole number".to_string())?;
    if (min..=max).contains(&n) {
        Ok(n.to_string())
    } else {
        Err(format!("use a value from {min} to {max}"))
    }
}

fn validate_float(input: &str, min: f64, max: f64) -> Result<String, String> {
    let x: f64 = input
        .replace(',', ".")
        .parse()
        .map_err(|_| "enter a number".to_string())?;
    if !(min..=max).contains(&x) {
        return Err(format!("use a value from {min} to {max}"));
    }
    Ok(format_float(x))
}

/// `12` for whole numbers, otherwise one decimal (`12.5`).
pub fn format_float(x: f64) -> String {
    let rounded = (x * 10.0).round() / 10.0;
    if rounded.fract() == 0.0 {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded:.1}")
    }
}

/// Quotes `text` the way `config.rs` reads strings back.
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Parses `#rrggbb` (either case).
pub fn parse_hex(text: &str) -> Option<Rgb> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok();
    Some(Rgb::new(channel(0)?, channel(2)?, channel(4)?))
}

/// `#rrggbb`, lowercase.
pub fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}
