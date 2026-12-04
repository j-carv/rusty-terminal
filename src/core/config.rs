//! Parser for the `key = value` config format with `[sections]` (M9).
//!
//! Syntax:
//! - `#` or `;` starts a comment, alone on a line or after a value.
//! - `[name]` opens a section. `[themes.<name>]` defines a named colour theme and
//!   `[profile.<name>]` a shell for new tabs.
//! - `key = value`. Values are `"text"` (escapes `\" \\ \n \t \r`), integers,
//!   decimals, `true`/`false`, `#rrggbb` colours, or bare words such as `block`.
//!
//! Errors reject the whole file, so [`reload`] keeps the previous config. Unknown
//! sections and keys only produce warnings.

use super::chrome::palette::{Palette, RUSTY_DARK, RUSTY_LIGHT};
use super::layout::Direction;
use std::fmt;

/// Name of the default colour theme. `[colors] theme` falls back to it.
const BUILTIN_THEME: &str = "rusty-dark";

/// Default key bindings, written as they appear in `[keys]`.
const DEFAULT_KEYS: &[(&str, &str)] = &[
    ("ctrl+shift+t", "new_tab"),
    ("ctrl+shift+w", "close_pane"),
    ("alt+shift+plus", "split_vertical"),
    ("alt+shift+minus", "split_horizontal"),
    ("alt+up", "focus_up"),
    ("alt+down", "focus_down"),
    ("alt+left", "focus_left"),
    ("alt+right", "focus_right"),
    ("alt+shift+up", "resize_up"),
    ("alt+shift+down", "resize_down"),
    ("alt+shift+left", "resize_left"),
    ("alt+shift+right", "resize_right"),
    ("alt+shift+z", "toggle_zoom_pane"),
    ("ctrl+tab", "next_tab"),
    ("ctrl+shift+tab", "prev_tab"),
    ("ctrl+shift+pageup", "move_tab_left"),
    ("ctrl+shift+pagedown", "move_tab_right"),
    ("ctrl+shift+c", "copy"),
    ("ctrl+shift+v", "paste"),
    ("ctrl+insert", "copy"),
    ("shift+insert", "paste"),
    ("ctrl+shift+f", "search"),
    ("ctrl+plus", "font_increase"),
    ("ctrl+minus", "font_decrease"),
    ("ctrl+0", "font_reset"),
    ("ctrl+comma", "open_settings"),
    ("ctrl+shift+p", "command_palette"),
    ("shift+pageup", "scroll_page_up"),
    ("shift+pagedown", "scroll_page_down"),
    ("ctrl+shift+home", "scroll_to_top"),
    ("ctrl+shift+end", "scroll_to_bottom"),
    ("ctrl+shift+up", "scroll_to_prev_prompt"),
    ("ctrl+shift+down", "scroll_to_next_prompt"),
    ("ctrl+shift+o", "copy_last_output"),
    ("ctrl+alt+1", "select_tab_1"),
    ("ctrl+alt+2", "select_tab_2"),
    ("ctrl+alt+3", "select_tab_3"),
    ("ctrl+alt+4", "select_tab_4"),
    ("ctrl+alt+5", "select_tab_5"),
    ("ctrl+alt+6", "select_tab_6"),
    ("ctrl+alt+7", "select_tab_7"),
    ("ctrl+alt+8", "select_tab_8"),
    ("ctrl+alt+9", "select_tab_9"),
    ("ctrl+shift+1", "new_tab_profile_1"),
    ("ctrl+shift+2", "new_tab_profile_2"),
    ("ctrl+shift+3", "new_tab_profile_3"),
    ("ctrl+shift+4", "new_tab_profile_4"),
    ("ctrl+shift+5", "new_tab_profile_5"),
    ("ctrl+shift+6", "new_tab_profile_6"),
    ("ctrl+shift+7", "new_tab_profile_7"),
    ("ctrl+shift+8", "new_tab_profile_8"),
    ("ctrl+shift+9", "new_tab_profile_9"),
];

/// Campbell palette (the classic console theme, still available as `campbell`), colours 0 to 15.
const CAMPBELL: [Rgb; 16] = [
    Rgb::new(0x0C, 0x0C, 0x0C),
    Rgb::new(0xC5, 0x0F, 0x1F),
    Rgb::new(0x13, 0xA1, 0x0E),
    Rgb::new(0xC1, 0x9C, 0x00),
    Rgb::new(0x00, 0x37, 0xDA),
    Rgb::new(0x88, 0x17, 0x98),
    Rgb::new(0x3A, 0x96, 0xDD),
    Rgb::new(0xCC, 0xCC, 0xCC),
    Rgb::new(0x76, 0x76, 0x76),
    Rgb::new(0xE7, 0x48, 0x56),
    Rgb::new(0x16, 0xC6, 0x0C),
    Rgb::new(0xF9, 0xF1, 0xA5),
    Rgb::new(0x3B, 0x78, 0xFF),
    Rgb::new(0xB4, 0x00, 0x9E),
    Rgb::new(0x61, 0xD6, 0xD6),
    Rgb::new(0xF2, 0xF2, 0xF2),
];

/// An opaque colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
}

impl Rgb {
    /// Builds a colour from its channels.
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Rgb { r, g, b }
    }
}

/// How the edges of the letters are smoothed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Antialias {
    /// Shades of the text colour, along both axes: curves and diagonals come out smooth.
    Grayscale,
    /// Subpixel colour (ClearType): sharper stems, but nothing is smoothed along the vertical
    /// axis, so curves and diagonals show steps.
    ClearType,
    /// No smoothing.
    Off,
}

/// `[font]`: text font with a fallback family.
#[derive(Debug, Clone, PartialEq)]
pub struct Font {
    /// Preferred family.
    pub family: String,
    /// Families tried, in order, when `family` is not installed and, before the built-in chain,
    /// for characters the chosen font has no glyph for (comma separated list).
    pub fallback: String,
    /// Size in points (4 to 100).
    pub size: f32,
    /// Draw box, block, Powerline and Braille glyphs with built-in shapes instead of the font.
    pub builtin_glyphs: bool,
    /// Edge smoothing of the text.
    pub antialias: Antialias,
}

/// Which of the two embedded application icons the window shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconChoice {
    /// Oxidised iron plate (default).
    Rusted,
    /// Glowing forged iron.
    Forged,
}

/// Where the settings open (`[window] settings_ui`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsUi {
    /// A panel inside the window, over the body (`Ctrl+,`; docs/MODAL-UI.md).
    Modal,
    /// The settings program in a window of its own.
    Window,
}

/// `[window]`: initial size, padding, icon and where the settings open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    /// Columns (10 to 1000).
    pub cols: u32,
    /// Rows (2 to 500).
    pub rows: u32,
    /// Inner margin in pixels at 96 DPI (0 to 100).
    pub padding: u32,
    /// Window and taskbar icon.
    pub icon: IconChoice,
    /// Where `Ctrl+,` opens the settings.
    pub settings_ui: SettingsUi,
    /// Where the quake key brings the window down: percent of the height of the work area (20
    /// to 100), percent of its width (30 to 100), and the screen.
    pub quake_height: u32,
    pub quake_width: u32,
    pub quake_monitor: QuakeMonitor,
}

impl Window {
    /// The place the window takes when the quake key brings it down.
    pub fn quake(&self) -> Quake {
        Quake {
            height: self.quake_height,
            width: self.quake_width,
            monitor: self.quake_monitor,
        }
    }
}

/// `[window] quake_*` together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Quake {
    /// Percent of the height of the work area (20 to 100).
    pub height: u32,
    /// Percent of its width (30 to 100), centred.
    pub width: u32,
    pub monitor: QuakeMonitor,
}

/// The screen the quake key brings the window down on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuakeMonitor {
    Primary,
    /// The one the mouse pointer is on.
    Pointer,
}

/// `[scrollback]`: history kept above the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scrollback {
    /// Lines kept (0 to 1000000). 0 disables the history.
    pub lines: u32,
}

/// Cursor shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CursorStyle {
    /// Filled block.
    Block,
    /// Vertical bar.
    Bar,
    /// Underline.
    Underline,
}

/// `[cursor]`: shape and blinking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cursor {
    /// Shape.
    pub style: CursorStyle,
    /// Whether the cursor blinks.
    pub blink: bool,
}

/// `[colors]`: the resolved palette (selected theme plus direct overrides).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Colors {
    /// Name of the selected theme.
    pub theme: String,
    /// Default text colour.
    pub foreground: Rgb,
    /// Default background colour.
    pub background: Rgb,
    /// Cursor colour.
    pub cursor: Rgb,
    /// Selection highlight colour.
    pub selection: Rgb,
    /// The 16 ANSI colours.
    pub palette: [Rgb; 16],
}

impl Colors {
    /// The terminal colours of a chrome palette, tagged with its theme name.
    fn from_palette(p: &Palette) -> Colors {
        Colors {
            theme: p.name.into(),
            foreground: p.foreground,
            background: p.background,
            cursor: p.cursor,
            selection: p.selection,
            palette: p.ansi,
        }
    }
}

impl Default for Colors {
    fn default() -> Self {
        Colors::from_palette(&RUSTY_DARK)
    }
}

/// The built-in theme called `name` (case and `-`/`_`/space differences are ignored), with
/// its canonical name. `rusty-dark` is the default; `campbell` is the classic console look.
fn builtin_theme(name: &str) -> Option<Colors> {
    let key: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '_' | ' ' => '-',
            c => c.to_ascii_lowercase(),
        })
        .collect();
    match key.as_str() {
        "rusty-dark" => Some(Colors::from_palette(&RUSTY_DARK)),
        "rusty-light" => Some(Colors::from_palette(&RUSTY_LIGHT)),
        "campbell" => Some(Colors {
            theme: "campbell".into(),
            foreground: Rgb::new(0xCC, 0xCC, 0xCC),
            background: Rgb::new(0x0C, 0x0C, 0x0C),
            cursor: Rgb::new(0xFF, 0xFF, 0xFF),
            selection: Rgb::new(0x26, 0x4F, 0x78),
            palette: CAMPBELL,
        }),
        _ => None,
    }
}

/// What a right click does (when the program is not tracking the mouse).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightClick {
    /// Show the context menu.
    Menu,
    /// Copy the selection if there is one (and clear it), otherwise paste.
    CopyOrPaste,
    /// Always paste.
    Paste,
    /// Nothing.
    Nothing,
}

/// `[mouse]`: pointer behaviour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mouse {
    /// On the alternate screen, a program that did not ask for mouse events gets the wheel as
    /// arrow keys (as xterm's alternate scroll mode does), so `less` and `vim` scroll.
    pub alternate_scroll: bool,
    /// Right click.
    pub right_click: RightClick,
}

/// `[clipboard]`: copy and paste behaviour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clipboard {
    /// `Ctrl+C` copies (and clears) the selection when there is one, otherwise it goes to the
    /// program as usual (interrupt).
    pub smart_ctrl_c: bool,
    /// `Ctrl+V` pastes instead of reaching the program.
    pub ctrl_v_paste: bool,
    /// Asks before pasting several lines and drops the line end after the last one
    /// (`core::paste`).
    pub safe_paste: bool,
    /// A program may set the clipboard with OSC 52.
    pub osc52_write: bool,
    /// A program may read the clipboard with OSC 52 (off by default: any program that can
    /// print to the terminal could read what was copied).
    pub osc52_read: bool,
    /// Largest OSC 52 payload accepted or sent, in bytes of text (1 to 16777216).
    pub osc52_max_bytes: u32,
}

/// `[shell_integration]`: what the window does with the marks and events of shells that speak
/// OSC 133 (the Rusty prompt, and the scripts of other terminals).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellIntegration {
    /// Ticks for finished commands on the scrollbar (muted ok, red failed).
    pub marks: bool,
    /// A command that ran at least this many seconds and ended out of sight flashes the
    /// taskbar button and lights its tab (0 turns it off).
    pub notify_after_secs: u32,
    /// Command that Ctrl+click on `file:line:col` runs; `{path}`, `{line}` and `{col}` are
    /// replaced. Empty turns it off.
    pub editor: String,
}

/// Which header wordmark `rusty-config` draws (`[graphics] logo`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogoMode {
    /// The picture when the terminal draws pictures, else text (default).
    Auto,
    /// The picture, unless `RUSTY_GRAPHICS` is 0 (graphics off in Rusty).
    Image,
    /// Text, without asking the terminal anything.
    Text,
}

/// `[graphics]`: inline images (the kitty graphics protocol and sixel).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Graphics {
    /// Programs may show images; off hides the capability (DA1, the `RUSTY_GRAPHICS` variable).
    pub enabled: bool,
    /// Decoded pixels one terminal keeps, in MiB (4 to 256); the oldest images go first.
    pub memory_mb: u32,
    /// The header wordmark of `rusty-config`: picture, text, or picked by the terminal.
    pub logo: LogoMode,
}

/// `[mods]`: the Luau mods to run (docs/MODS.md). Nothing is loaded while the list is empty.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mods {
    /// Folder names under `%APPDATA%\Rusty\mods`, in the order the mods run.
    pub enabled: Vec<String>,
}

/// `[shell]`: program started in each new tab, and what the terminal prepares for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    /// Program command line, e.g. `pwsh.exe`. `auto` (the default) picks `pwsh.exe`, then
    /// `powershell.exe`, then `cmd.exe`, whichever is installed.
    pub program: String,
    /// Put the Rusty Unix commands (`ls`, `grep`...) in front of the shell's `PATH`.
    pub unix_tools: bool,
    /// Start PowerShell with the script that removes the aliases that hide those commands.
    pub unix_aliases: bool,
    /// Start PowerShell with the Rusty prompt and shell integration script (off by default).
    pub rusty_prompt: bool,
    /// List the commands already used that look like the one being typed (needs the marks of
    /// the Rusty prompt, or of another shell that sends OSC 133).
    pub suggestions: bool,
}

/// `[profile.<name>]`: a shell that a tab can start with (`new_tab_profile_N`, the "+" menu).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// The part of the section name after `profile.`, shown in menus.
    pub name: String,
    /// Command line of the shell.
    pub command: String,
    /// Folder the shell starts in when nothing better is known.
    pub cwd: Option<String>,
    /// Icon of the tab: `rusted`, `forged` or the path of an `.ico` file.
    pub icon: Option<String>,
    /// Title of the tab until the program sets one (the name when absent).
    pub title: Option<String>,
    /// Name of the theme its tabs wear instead of `[colors] theme`.
    pub theme: Option<String>,
    /// The colours of `theme`, once the whole file is read (`None` without one, or when no
    /// theme has that name).
    pub colors: Option<Colors>,
}

/// Name of a key, independent of the keyboard layout. The platform layer maps virtual keys onto it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum KeyName {
    /// Letter (lowercase) or digit.
    Char(char),
    /// Function key, 1 to 24.
    F(u8),
    /// Up arrow.
    Up,
    /// Down arrow.
    Down,
    /// Left arrow.
    Left,
    /// Right arrow.
    Right,
    /// Tab.
    Tab,
    /// Enter.
    Enter,
    /// Escape.
    Escape,
    /// Space bar.
    Space,
    /// Backspace.
    Backspace,
    /// Home.
    Home,
    /// End.
    End,
    /// Page Up.
    PageUp,
    /// Page Down.
    PageDown,
    /// Insert.
    Insert,
    /// Delete.
    Delete,
    /// The `=`/`+` key.
    Plus,
    /// The `-`/`_` key.
    Minus,
    /// The `,` key.
    Comma,
    /// The `.` key.
    Period,
}

/// A key press: modifier flags plus the key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyChord {
    /// Control held.
    pub ctrl: bool,
    /// Alt held.
    pub alt: bool,
    /// Shift held.
    pub shift: bool,
    /// The key.
    pub key: KeyName,
}

/// What a key binding does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Open a new tab.
    NewTab,
    /// Close the active tab.
    CloseTab,
    /// Close the focused pane.
    ClosePane,
    /// Activate the next tab.
    NextTab,
    /// Activate the previous tab.
    PrevTab,
    /// Move the active tab one place left.
    MoveTabLeft,
    /// Move the active tab one place right.
    MoveTabRight,
    /// Activate tab `n` (1 to 9; 9 is always the last tab).
    SelectTab(u8),
    /// Open a new tab with profile `n` (1 to 9, in the order of the "+" menu).
    NewTabProfile(u8),
    /// Split the focused pane with a vertical divider (side by side).
    SplitVertical,
    /// Split the focused pane with a horizontal divider (stacked).
    SplitHorizontal,
    /// Move focus towards a direction.
    Focus(Direction),
    /// Move the focused pane's edge towards a direction.
    Resize(Direction),
    /// Make the focused pane fill the tab, or show all the panes again.
    ToggleZoomPane,
    /// Copy the selection.
    Copy,
    /// Paste the clipboard.
    Paste,
    /// Open the search bar.
    Search,
    /// Open the settings window (`rusty-config`).
    OpenSettings,
    /// Open the command palette: every command by name, with its key.
    CommandPalette,
    /// The quake key. The chord bound to it works from any program: it brings the window down
    /// from the top of the screen and, pressed with the window in front, hides it.
    ToggleQuake,
    /// Larger font.
    FontIncrease,
    /// Smaller font.
    FontDecrease,
    /// Default font size.
    FontReset,
    /// Scroll the view one page toward older lines.
    ScrollPageUp,
    /// Scroll the view one page toward newer lines.
    ScrollPageDown,
    /// Scroll the view to the oldest line.
    ScrollToTop,
    /// Scroll the view back to the live screen.
    ScrollToBottom,
    /// Scroll the view to the previous shell prompt (OSC 133).
    ScrollToPrevPrompt,
    /// Scroll the view to the next shell prompt, or to the live screen after the last one.
    ScrollToNextPrompt,
    /// Select the output of the last command.
    SelectLastOutput,
    /// Copy the output of the last command to the clipboard.
    CopyLastOutput,
}

/// A fully resolved configuration. Absent keys hold their defaults.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// `[font]`.
    pub font: Font,
    /// `[window]`.
    pub window: Window,
    /// `[scrollback]`.
    pub scrollback: Scrollback,
    /// `[cursor]`.
    pub cursor: Cursor,
    /// `[colors]` and `[themes.*]`, resolved.
    pub colors: Colors,
    /// `[mouse]`.
    pub mouse: Mouse,
    /// `[clipboard]`.
    pub clipboard: Clipboard,
    /// `[keys]`: chord to action.
    pub keys: KeyMap,
    /// `[shell]`.
    pub shell: Shell,
    /// `[shell_integration]`.
    pub shell_integration: ShellIntegration,
    /// `[graphics]`.
    pub graphics: Graphics,
    /// `[mods]`.
    pub mods: Mods,
    /// `[profile.<name>]` sections, in file order.
    pub profiles: Vec<Profile>,
    /// `[mods.<name>]` sections: the values given to the settings a mod declares, as
    /// `(mod, key, text)`. The mod's `mod.ini` says what each text has to be, so nothing is
    /// checked here.
    pub mod_settings: Vec<(String, String, String)>,
}

/// The `[keys]` table: chord to action, kept sorted by chord. A sorted `Vec` rather than a
/// `BTreeMap` because there are a few dozen entries, looked up once per key press, and the
/// B-tree code for this pair of types weighed ~10 KiB in the binary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyMap(Vec<(KeyChord, Action)>);

impl KeyMap {
    fn find(&self, chord: &KeyChord) -> Result<usize, usize> {
        self.0.binary_search_by(|(c, _)| c.cmp(chord))
    }

    /// The action bound to `chord`.
    pub fn get(&self, chord: &KeyChord) -> Option<&Action> {
        self.find(chord).ok().map(|i| &self.0[i].1)
    }

    /// Whether `chord` is bound.
    pub fn contains_key(&self, chord: &KeyChord) -> bool {
        self.find(chord).is_ok()
    }

    /// Binds `chord`, returning the action it had.
    pub fn insert(&mut self, chord: KeyChord, action: Action) -> Option<Action> {
        match self.find(&chord) {
            Ok(i) => Some(std::mem::replace(&mut self.0[i].1, action)),
            Err(i) => {
                self.0.insert(i, (chord, action));
                None
            }
        }
    }

    /// Unbinds `chord`, returning the action it had.
    pub fn remove(&mut self, chord: &KeyChord) -> Option<Action> {
        self.find(chord).ok().map(|i| self.0.remove(i).1)
    }

    /// A chord bound to `action` (the first in chord order), if any.
    pub fn chord_of(&self, action: Action) -> Option<KeyChord> {
        self.0.iter().find(|(_, a)| *a == action).map(|(c, _)| *c)
    }

    /// Number of bindings.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether nothing is bound.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Bindings in chord order.
    pub fn iter(&self) -> impl Iterator<Item = (&KeyChord, &Action)> {
        self.0.iter().map(|(c, a)| (c, a))
    }
}

impl<'a> IntoIterator for &'a KeyMap {
    type Item = (&'a KeyChord, &'a Action);
    type IntoIter = std::iter::Map<
        std::slice::Iter<'a, (KeyChord, Action)>,
        fn(&'a (KeyChord, Action)) -> (&'a KeyChord, &'a Action),
    >;

    fn into_iter(self) -> Self::IntoIter {
        self.0.iter().map(|(c, a)| (c, a))
    }
}

impl Config {
    /// The action bound to `chord`, if any.
    pub fn action_for(&self, chord: &KeyChord) -> Option<Action> {
        self.keys.get(chord).copied()
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            font: Font {
                family: "Cascadia Mono".into(),
                fallback: "Cascadia Code, Consolas".into(),
                size: 12.0,
                builtin_glyphs: true,
                antialias: Antialias::Grayscale,
            },
            window: Window {
                cols: 120,
                rows: 30,
                padding: 8,
                icon: IconChoice::Rusted,
                settings_ui: SettingsUi::Modal,
                quake_height: 50,
                quake_width: 100,
                quake_monitor: QuakeMonitor::Primary,
            },
            scrollback: Scrollback { lines: 10_000 },
            cursor: Cursor {
                style: CursorStyle::Block,
                blink: true,
            },
            colors: Colors::default(),
            mouse: Mouse {
                alternate_scroll: true,
                right_click: RightClick::Menu,
            },
            clipboard: Clipboard {
                smart_ctrl_c: true,
                ctrl_v_paste: true,
                safe_paste: true,
                osc52_write: true,
                osc52_read: false,
                osc52_max_bytes: 1_000_000,
            },
            keys: default_keys(),
            shell: Shell {
                program: "auto".into(),
                unix_tools: true,
                unix_aliases: true,
                rusty_prompt: false,
                suggestions: true,
            },
            shell_integration: ShellIntegration {
                marks: true,
                notify_after_secs: 10,
                editor: String::new(),
            },
            graphics: Graphics {
                enabled: true,
                memory_mb: 32,
                logo: LogoMode::Auto,
            },
            mods: Mods::default(),
            profiles: Vec::new(),
            mod_settings: Vec::new(),
        }
    }
}

/// How serious a diagnostic is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// The file is rejected.
    Error,
    /// Reported, but the file still loads.
    Warning,
}

/// A problem found while reading the config, with its 1-based line number.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    /// Line the problem is on.
    pub line: usize,
    /// Error or warning.
    pub severity: Severity,
    /// What is wrong.
    pub message: String,
}

impl ConfigError {
    /// True for errors (which reject the file), false for warnings.
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let severity = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        write!(f, "line {}: {severity}: {}", self.line, self.message)
    }
}

/// Parses `text`. Returns the config, or every diagnostic if there is any error.
/// Warnings are dropped on success; use [`parse_report`] or [`reload`] to see them.
pub fn parse(text: &str) -> Result<Config, Vec<ConfigError>> {
    let (config, diags) = parse_report(text);
    if diags.iter().any(ConfigError::is_error) {
        Err(diags)
    } else {
        Ok(config)
    }
}

/// Parses `text` and returns the config together with every error and warning.
/// Values that failed keep their defaults, so only use the config if there are no errors.
pub fn parse_report(text: &str) -> (Config, Vec<ConfigError>) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut parser = Parser::default();
    for (index, line) in text.lines().enumerate() {
        parser.line(index + 1, line);
    }
    parser.finish()
}

/// Loads `text` over `prev`. If there are errors, returns a clone of `prev` and the
/// diagnostics. Otherwise returns the new config and any warnings.
pub fn reload(prev: &Config, text: &str) -> (Config, Vec<ConfigError>) {
    let (config, diags) = parse_report(text);
    if diags.iter().any(ConfigError::is_error) {
        (prev.clone(), diags)
    } else {
        (config, diags)
    }
}

fn default_keys() -> KeyMap {
    // Inserting one by one: a later duplicate replaces the earlier one.
    let mut keys = KeyMap::default();
    for (chord, action) in DEFAULT_KEYS {
        if let (Ok(chord), Ok(action)) = (parse_chord(chord), parse_action(action)) {
            keys.insert(chord, action);
        }
    }
    keys
}

/// Section the parser is in. It decides which keys are valid.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
enum Section {
    /// Before any header. Keys here are ignored with a warning.
    #[default]
    Top,
    Font,
    Window,
    Scrollback,
    Cursor,
    Colors,
    Mouse,
    Clipboard,
    Keys,
    Shell,
    ShellIntegration,
    Graphics,
    Mods,
    /// `[mods.<name>]`.
    ModSettings(String),
    /// `[themes.<name>]`.
    Theme(String),
    /// `[profile.<name>]`.
    Profile(String),
    /// Unknown header. Its keys are skipped (the header already warned).
    Unknown,
}

/// A key that could not be applied.
enum Problem {
    /// No such key in this section (a warning).
    Unknown,
    /// The key exists but the value is wrong (an error).
    Invalid(String),
}

/// Colour settings that may be given in `[colors]` or `[themes.<name>]`.
#[derive(Debug, Clone, Default)]
struct ColorOverrides {
    foreground: Option<Rgb>,
    background: Option<Rgb>,
    cursor: Option<Rgb>,
    selection: Option<Rgb>,
    palette: [Option<Rgb>; 16],
}

impl ColorOverrides {
    fn apply_to(&self, colors: &mut Colors) {
        set_if(&mut colors.foreground, self.foreground);
        set_if(&mut colors.background, self.background);
        set_if(&mut colors.cursor, self.cursor);
        set_if(&mut colors.selection, self.selection);
        for (slot, value) in colors.palette.iter_mut().zip(self.palette) {
            set_if(slot, value);
        }
    }
}

fn set_if(slot: &mut Rgb, value: Option<Rgb>) {
    if let Some(value) = value {
        *slot = value;
    }
}

#[derive(Default)]
struct Parser {
    cfg: Config,
    section: Section,
    /// Colour overrides per `[themes.<name>]`.
    themes: Vec<(String, ColorOverrides)>,
    /// Colour keys written directly under `[colors]`.
    colors: ColorOverrides,
    /// Line of the `[colors] theme` assignment, for the unknown-theme warning.
    theme_line: usize,
    /// Profiles with the line of their first header, for the "no command" warning.
    profiles: Vec<(Profile, usize)>,
    diags: Vec<ConfigError>,
}

impl Parser {
    fn line(&mut self, n: usize, raw: &str) {
        let line = raw.trim();
        if line.is_empty() || is_comment(line) {
            return;
        }
        match line.strip_prefix('[') {
            Some(rest) => self.header(n, rest),
            None => self.assignment(n, line),
        }
    }

    /// `rest` is the line after `[`.
    fn header(&mut self, n: usize, rest: &str) {
        let Some(end) = rest.find(']') else {
            self.error(n, "unterminated section header");
            self.section = Section::Unknown;
            return;
        };
        if !is_blank_or_comment(&rest[end + 1..]) {
            self.error(n, "unexpected text after section header");
        }
        let name = rest[..end].trim();
        self.section = match section_named(name) {
            Some(section) => section,
            None => {
                self.warning(n, format!("unknown section [{name}], its keys are ignored"));
                Section::Unknown
            }
        };
        if let Section::Profile(profile) = &self.section {
            if !self.profiles.iter().any(|(p, _)| &p.name == profile) {
                let new = Profile {
                    name: profile.clone(),
                    command: String::new(),
                    cwd: None,
                    icon: None,
                    title: None,
                    theme: None,
                    colors: None,
                };
                self.profiles.push((new, n));
            }
        }
    }

    fn assignment(&mut self, n: usize, text: &str) {
        let Some((key, value_text)) = text.split_once('=') else {
            self.error(n, "expected `key = value`");
            return;
        };
        let key = key.trim();
        if key.is_empty() {
            self.error(n, "missing key before `=`");
            return;
        }
        match self.section {
            Section::Unknown => return,
            Section::Top => {
                self.warning(n, "key outside any section, ignored");
                return;
            }
            _ => {}
        }
        let (value, rest) = match parse_value(value_text.trim_start()) {
            Ok(parsed) => parsed,
            Err(message) => {
                self.error(n, message);
                return;
            }
        };
        if !is_blank_or_comment(rest) {
            self.error(n, "unexpected text after value");
            return;
        }
        self.apply_line(n, key, &value);
    }

    fn apply_line(&mut self, n: usize, key: &str, value: &Value) {
        match self.apply(key, value) {
            Ok(()) => {
                if key == "theme" && self.section == Section::Colors {
                    self.theme_line = n;
                }
            }
            Err(Problem::Unknown) => {
                let message = format!("unknown key `{key}` in {}", label(&self.section));
                self.warning(n, message);
            }
            Err(Problem::Invalid(message)) => self.error(n, format!("`{key}`: {message}")),
        }
    }

    fn apply(&mut self, key: &str, v: &Value) -> Result<(), Problem> {
        match &self.section {
            Section::Font => font_key(&mut self.cfg.font, key, v),
            Section::Window => window_key(&mut self.cfg.window, key, v),
            Section::Scrollback => scrollback_key(&mut self.cfg.scrollback, key, v),
            Section::Cursor => cursor_key(&mut self.cfg.cursor, key, v),
            Section::Shell => shell_key(&mut self.cfg.shell, key, v),
            Section::ShellIntegration => {
                shell_integration_key(&mut self.cfg.shell_integration, key, v)
            }
            Section::Graphics => graphics_key(&mut self.cfg.graphics, key, v),
            Section::Mods => mods_key(&mut self.cfg.mods, key, v),
            Section::ModSettings(name) => {
                let settings = &mut self.cfg.mod_settings;
                settings.retain(|(m, k, _)| !(m == name && k == key));
                settings.push((name.clone(), key.to_string(), plain_text(v)));
                Ok(())
            }
            Section::Mouse => mouse_key(&mut self.cfg.mouse, key, v),
            Section::Clipboard => clipboard_key(&mut self.cfg.clipboard, key, v),
            Section::Keys => binding(&mut self.cfg.keys, key, v),
            Section::Colors if key == "theme" => {
                self.cfg.colors.theme = want_text(v)?;
                Ok(())
            }
            Section::Colors => color_key(&mut self.colors, key, v),
            Section::Theme(name) => {
                let at = match self.themes.iter().position(|(n, _)| n == name) {
                    Some(at) => at,
                    None => {
                        self.themes.push((name.clone(), ColorOverrides::default()));
                        self.themes.len() - 1
                    }
                };
                color_key(&mut self.themes[at].1, key, v)
            }
            Section::Profile(name) => match self.profiles.iter_mut().find(|(p, _)| &p.name == name)
            {
                Some((profile, _)) => profile_key(profile, key, v),
                None => Ok(()),
            },
            Section::Top | Section::Unknown => Ok(()),
        }
    }

    fn finish(mut self) -> (Config, Vec<ConfigError>) {
        let name = self.cfg.colors.theme.clone();
        match self.themes.iter().find(|(n, _)| *n == name) {
            Some((_, overrides)) => overrides.apply_to(&mut self.cfg.colors),
            None => match builtin_theme(&name) {
                Some(colors) => self.cfg.colors = colors,
                None => {
                    let message = format!("unknown theme `{name}`, using `{BUILTIN_THEME}`");
                    self.diags.push(ConfigError {
                        line: self.theme_line,
                        severity: Severity::Warning,
                        message,
                    });
                    self.cfg.colors.theme = BUILTIN_THEME.into();
                }
            },
        }
        self.colors.apply_to(&mut self.cfg.colors);
        for (mut profile, line) in std::mem::take(&mut self.profiles) {
            if let Some(name) = profile.theme.clone() {
                profile.colors = self.theme_colors(&name);
                if profile.colors.is_none() {
                    let message = format!("profile `{}`: unknown theme `{name}`", profile.name);
                    self.warning(line, message);
                }
            }
            if profile.command.trim().is_empty() {
                let message = format!("profile `{}` has no `command`, ignored", profile.name);
                self.warning(line, message);
            } else {
                self.cfg.profiles.push(profile);
            }
        }
        (self.cfg, self.diags)
    }

    /// The colours of the theme called `name`: a `[themes.<name>]` of the file (over the default
    /// colours), else a built-in one.
    fn theme_colors(&self, name: &str) -> Option<Colors> {
        match self.themes.iter().find(|(n, _)| n == name) {
            Some((_, overrides)) => {
                let mut colors = Colors {
                    theme: name.to_string(),
                    ..Colors::default()
                };
                overrides.apply_to(&mut colors);
                Some(colors)
            }
            None => builtin_theme(name),
        }
    }

    fn error(&mut self, line: usize, message: impl Into<String>) {
        self.diags.push(ConfigError {
            line,
            severity: Severity::Error,
            message: message.into(),
        });
    }

    fn warning(&mut self, line: usize, message: impl Into<String>) {
        self.diags.push(ConfigError {
            line,
            severity: Severity::Warning,
            message: message.into(),
        });
    }
}

fn is_comment(text: &str) -> bool {
    text.starts_with(['#', ';'])
}

fn is_blank_or_comment(text: &str) -> bool {
    let text = text.trim_start();
    text.is_empty() || is_comment(text)
}

fn label(section: &Section) -> String {
    match section {
        Section::Top => "no section".into(),
        Section::Font => "[font]".into(),
        Section::Window => "[window]".into(),
        Section::Scrollback => "[scrollback]".into(),
        Section::Cursor => "[cursor]".into(),
        Section::Colors => "[colors]".into(),
        Section::Mouse => "[mouse]".into(),
        Section::Clipboard => "[clipboard]".into(),
        Section::Keys => "[keys]".into(),
        Section::Shell => "[shell]".into(),
        Section::ShellIntegration => "[shell_integration]".into(),
        Section::Graphics => "[graphics]".into(),
        Section::Mods => "[mods]".into(),
        Section::ModSettings(name) => format!("[mods.{name}]"),
        Section::Theme(name) => format!("[themes.{name}]"),
        Section::Profile(name) => format!("[profile.{name}]"),
        Section::Unknown => "an unknown section".into(),
    }
}

fn section_named(name: &str) -> Option<Section> {
    Some(match name {
        "font" => Section::Font,
        "window" => Section::Window,
        "scrollback" => Section::Scrollback,
        "cursor" => Section::Cursor,
        "colors" => Section::Colors,
        "mouse" => Section::Mouse,
        "clipboard" => Section::Clipboard,
        "keys" => Section::Keys,
        "shell" => Section::Shell,
        "shell_integration" => Section::ShellIntegration,
        "graphics" => Section::Graphics,
        "mods" => Section::Mods,
        _ => {
            if let Some(name) = name.strip_prefix("mods.") {
                let valid = mod_names(name).is_ok_and(|names| names.len() == 1);
                return valid.then(|| Section::ModSettings(name.trim().to_string()));
            }
            if let Some(profile) = name.strip_prefix("profile.") {
                let profile = profile.trim();
                let valid = !profile.is_empty() && !profile.chars().any(char::is_control);
                return valid.then(|| Section::Profile(profile.to_string()));
            }
            let theme = name.strip_prefix("themes.")?;
            let valid = !theme.is_empty()
                && theme
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
            if !valid {
                return None;
            }
            Section::Theme(theme.to_string())
        }
    })
}

/// A parsed value, before it is checked against the key it is assigned to.
#[derive(Debug, Clone, PartialEq)]
enum Value {
    /// Quoted string.
    Text(String),
    /// Bare word, such as `block`.
    Word(String),
    Int(i64),
    /// A decimal number: its value and its text, normalised (no leading or trailing zeros),
    /// which is what error messages print.
    Float(f64, String),
    Bool(bool),
    Color(Rgb),
}

impl Value {
    fn kind(&self) -> &'static str {
        match self {
            Value::Text(_) => "a string",
            Value::Word(_) => "a word",
            Value::Int(_) => "an integer",
            Value::Float(..) => "a number",
            Value::Bool(_) => "true or false",
            Value::Color(_) => "a color",
        }
    }
}

/// Parses the value at the start of `s`. Returns it and the text after it.
fn parse_value(s: &str) -> Result<(Value, &str), String> {
    if let Some(body) = s.strip_prefix('"') {
        let (text, rest) = parse_string(body)?;
        return Ok((Value::Text(text), rest));
    }
    let (token, rest) = split_token(s);
    if token.is_empty() {
        return Err("missing value".into());
    }
    let value = if token.starts_with('#') {
        Value::Color(parse_color(token)?)
    } else {
        classify(token)?
    };
    Ok((value, rest))
}

/// Parses a quoted string whose opening quote is already consumed. Returns the text
/// and what follows the closing quote.
fn parse_string(body: &str) -> Result<(String, &str), String> {
    let mut out = String::new();
    let mut chars = body.char_indices();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Ok((out, &body[i + 1..])),
            '\\' => {
                let Some((_, escaped)) = chars.next() else {
                    break;
                };
                out.push(match escaped {
                    '"' => '"',
                    '\\' => '\\',
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    other => return Err(format!("invalid escape `\\{other}`")),
                });
            }
            _ => out.push(c),
        }
    }
    Err("unterminated string".into())
}

/// Splits a bare token off the front: up to whitespace or `;`.
fn split_token(s: &str) -> (&str, &str) {
    let end = s
        .find(|c: char| c.is_whitespace() || c == ';')
        .unwrap_or(s.len());
    s.split_at(end)
}

fn classify(token: &str) -> Result<Value, String> {
    match token {
        "true" => Ok(Value::Bool(true)),
        "false" => Ok(Value::Bool(false)),
        _ if is_int(token) => token
            .parse::<i64>()
            .map(Value::Int)
            .map_err(|_| format!("number `{token}` is out of range")),
        _ if is_decimal(token) => Ok(Value::Float(parse_decimal(token), normalize_decimal(token))),
        _ => Ok(Value::Word(token.to_string())),
    }
}

/// Value of a `-?digits.digits` token. The first 15 significant digits are exact (an integer
/// below 2^53 divided by an exactly representable power of ten is correctly rounded, so the
/// result is the one `str::parse::<f64>` gives); later digits only round the 15th. This
/// replaces the standard float parser, whose tables weigh ~25 KiB in the binary.
fn parse_decimal(token: &str) -> f64 {
    let (negative, body) = match token.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, token),
    };
    const LIMIT: u64 = 100_000_000_000_000;
    let (mut mantissa, mut exp10, mut dot) = (0u64, 0i32, false);
    let mut round_up = None;
    for b in body.bytes() {
        if b == b'.' {
            dot = true;
            continue;
        }
        let d = u64::from(b - b'0');
        if mantissa < LIMIT {
            mantissa = mantissa * 10 + d;
            exp10 -= i32::from(dot);
        } else {
            round_up.get_or_insert(d >= 5);
            exp10 += i32::from(!dot);
        }
    }
    if round_up == Some(true) {
        mantissa += 1;
    }
    let mut value = mantissa as f64;
    // Powers of ten up to 10^22 are exact in an f64; beyond that the value is far outside any
    // range a setting accepts, so the extra rounding is harmless.
    let mut left = exp10.unsigned_abs();
    while left > 0 {
        let step = left.min(22);
        let power = (0..step).fold(1.0f64, |p, _| p * 10.0);
        value = if exp10 < 0 {
            value / power
        } else {
            value * power
        };
        left -= step;
    }
    if negative {
        -value
    } else {
        value
    }
}

/// The token as `f64`'s `Display` would print it for ordinary inputs: no leading zeros and
/// no trailing fractional zeros (`007.50` becomes `7.5`, `3.0` becomes `3`).
fn normalize_decimal(token: &str) -> String {
    let (sign, body) = match token.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", token),
    };
    let (whole, fraction) = body.split_once('.').unwrap_or((body, ""));
    let whole = whole.trim_start_matches('0');
    let fraction = fraction.trim_end_matches('0');
    let mut text = format!("{sign}{}", if whole.is_empty() { "0" } else { whole });
    if !fraction.is_empty() {
        text.push('.');
        text.push_str(fraction);
    }
    text
}

fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn is_int(token: &str) -> bool {
    all_digits(token.strip_prefix('-').unwrap_or(token))
}

fn is_decimal(token: &str) -> bool {
    let digits = token.strip_prefix('-').unwrap_or(token);
    match digits.split_once('.') {
        Some((whole, fraction)) => all_digits(whole) && all_digits(fraction),
        None => false,
    }
}

/// Parses `#rrggbb` (either case).
fn parse_color(token: &str) -> Result<Rgb, String> {
    let hex = &token[1..];
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("invalid color `{token}`, expected #rrggbb"));
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|e| e.to_string());
    Ok(Rgb::new(channel(0)?, channel(2)?, channel(4)?))
}

// `mismatch` and the `want_*` helpers stay out of line: each is called from dozens of key
// arms, and inlining their error paths (`format!`, `String`) cost ~3 KiB of binary.
#[inline(never)]
fn mismatch(expected: &str, found: &Value) -> Problem {
    Problem::Invalid(format!("expected {expected}, found {}", found.kind()))
}

#[inline(never)]
fn want_text(v: &Value) -> Result<String, Problem> {
    match v {
        Value::Text(s) | Value::Word(s) => Ok(s.clone()),
        _ => Err(mismatch("text", v)),
    }
}

#[inline(never)]
fn want_int(v: &Value, lo: i64, hi: i64) -> Result<u32, Problem> {
    let Value::Int(n) = v else {
        return Err(mismatch("an integer", v));
    };
    if !(lo..=hi).contains(n) {
        return Err(Problem::Invalid(format!("{n} is out of range {lo}..={hi}")));
    }
    u32::try_from(*n).map_err(|e| Problem::Invalid(e.to_string()))
}

/// The bounds are whole numbers so that messages never need float formatting (the standard
/// `f64` `Display` weighs ~30 KiB in the binary).
fn want_float(v: &Value, lo: i32, hi: i32) -> Result<f32, Problem> {
    let (x, text) = match v {
        Value::Int(n) => (*n as f64, n.to_string()),
        Value::Float(x, text) => (*x, text.clone()),
        _ => return Err(mismatch("a number", v)),
    };
    if !(f64::from(lo)..=f64::from(hi)).contains(&x) {
        return Err(Problem::Invalid(format!(
            "{text} is out of range {lo}..={hi}"
        )));
    }
    Ok(x as f32)
}

#[inline(never)]
fn want_bool(v: &Value) -> Result<bool, Problem> {
    match v {
        Value::Bool(b) => Ok(*b),
        _ => Err(mismatch("true or false", v)),
    }
}

fn want_color(v: &Value) -> Result<Rgb, Problem> {
    match v {
        Value::Color(c) => Ok(*c),
        _ => Err(mismatch("a #rrggbb color", v)),
    }
}

fn font_key(font: &mut Font, key: &str, v: &Value) -> Result<(), Problem> {
    match key {
        "family" => font.family = want_text(v)?,
        "fallback" => font.fallback = want_text(v)?,
        "size" => font.size = want_float(v, 4, 100)?,
        "builtin_glyphs" => font.builtin_glyphs = want_bool(v)?,
        "antialias" => {
            font.antialias = match want_text(v)?.as_str() {
                "grayscale" => Antialias::Grayscale,
                "cleartype" => Antialias::ClearType,
                "none" => Antialias::Off,
                other => {
                    return Err(Problem::Invalid(format!(
                        "unknown antialias `{other}`, expected grayscale, cleartype or none"
                    )))
                }
            }
        }
        _ => return Err(Problem::Unknown),
    }
    Ok(())
}

fn window_key(window: &mut Window, key: &str, v: &Value) -> Result<(), Problem> {
    match key {
        "cols" => window.cols = want_int(v, 10, 1000)?,
        "rows" => window.rows = want_int(v, 2, 500)?,
        "padding" => window.padding = want_int(v, 0, 100)?,
        "icon" => {
            window.icon = match want_text(v)?.as_str() {
                "rusted" => IconChoice::Rusted,
                "forged" => IconChoice::Forged,
                other => {
                    return Err(Problem::Invalid(format!(
                        "unknown icon `{other}`, expected rusted or forged"
                    )))
                }
            }
        }
        "settings_ui" => {
            window.settings_ui = match want_text(v)?.as_str() {
                "modal" => SettingsUi::Modal,
                "window" => SettingsUi::Window,
                other => {
                    return Err(Problem::Invalid(format!(
                        "unknown settings_ui `{other}`, expected modal or window"
                    )))
                }
            }
        }
        "quake_height" => window.quake_height = want_int(v, 20, 100)?,
        "quake_width" => window.quake_width = want_int(v, 30, 100)?,
        "quake_monitor" => {
            window.quake_monitor = match want_text(v)?.as_str() {
                "primary" => QuakeMonitor::Primary,
                "pointer" => QuakeMonitor::Pointer,
                other => {
                    return Err(Problem::Invalid(format!(
                        "unknown quake_monitor `{other}`, expected primary or pointer"
                    )))
                }
            }
        }
        _ => return Err(Problem::Unknown),
    }
    Ok(())
}

fn scrollback_key(scrollback: &mut Scrollback, key: &str, v: &Value) -> Result<(), Problem> {
    match key {
        "lines" => scrollback.lines = want_int(v, 0, 1_000_000)?,
        _ => return Err(Problem::Unknown),
    }
    Ok(())
}

fn cursor_key(cursor: &mut Cursor, key: &str, v: &Value) -> Result<(), Problem> {
    match key {
        "style" => {
            cursor.style = match want_text(v)?.as_str() {
                "block" => CursorStyle::Block,
                "bar" => CursorStyle::Bar,
                "underline" => CursorStyle::Underline,
                other => {
                    return Err(Problem::Invalid(format!(
                        "unknown cursor style `{other}`, expected block, bar or underline"
                    )))
                }
            }
        }
        "blink" => cursor.blink = want_bool(v)?,
        _ => return Err(Problem::Unknown),
    }
    Ok(())
}

fn mouse_key(mouse: &mut Mouse, key: &str, v: &Value) -> Result<(), Problem> {
    match key {
        "alternate_scroll" => mouse.alternate_scroll = want_bool(v)?,
        "right_click" => {
            mouse.right_click = match want_text(v)?.as_str() {
                "menu" => RightClick::Menu,
                "copy_or_paste" => RightClick::CopyOrPaste,
                "paste" => RightClick::Paste,
                "none" => RightClick::Nothing,
                other => {
                    return Err(Problem::Invalid(format!(
                "unknown right click action `{other}`, expected menu, copy_or_paste, paste or none"
            )))
                }
            }
        }
        _ => return Err(Problem::Unknown),
    }
    Ok(())
}

fn clipboard_key(clipboard: &mut Clipboard, key: &str, v: &Value) -> Result<(), Problem> {
    match key {
        "smart_ctrl_c" => clipboard.smart_ctrl_c = want_bool(v)?,
        "ctrl_v_paste" => clipboard.ctrl_v_paste = want_bool(v)?,
        "safe_paste" => clipboard.safe_paste = want_bool(v)?,
        "osc52_write" => clipboard.osc52_write = want_bool(v)?,
        "osc52_read" => clipboard.osc52_read = want_bool(v)?,
        "osc52_max_bytes" => clipboard.osc52_max_bytes = want_int(v, 1, 16_777_216)?,
        _ => return Err(Problem::Unknown),
    }
    Ok(())
}

fn shell_key(shell: &mut Shell, key: &str, v: &Value) -> Result<(), Problem> {
    match key {
        "program" => shell.program = want_text(v)?,
        "unix_tools" => shell.unix_tools = want_bool(v)?,
        "unix_aliases" => shell.unix_aliases = want_bool(v)?,
        "rusty_prompt" => shell.rusty_prompt = want_bool(v)?,
        "suggestions" => shell.suggestions = want_bool(v)?,
        _ => return Err(Problem::Unknown),
    }
    Ok(())
}

fn graphics_key(g: &mut Graphics, key: &str, v: &Value) -> Result<(), Problem> {
    match key {
        "enabled" => g.enabled = want_bool(v)?,
        "memory_mb" => g.memory_mb = want_int(v, 4, 256)?,
        "logo" => {
            g.logo = match want_text(v)?.as_str() {
                "auto" => LogoMode::Auto,
                "image" => LogoMode::Image,
                "text" => LogoMode::Text,
                other => {
                    return Err(Problem::Invalid(format!(
                        "unknown logo `{other}`, expected auto, image or text"
                    )))
                }
            }
        }
        _ => return Err(Problem::Unknown),
    }
    Ok(())
}

/// A value as the text a mod's setting reads (`core::mods::settings`).
fn plain_text(v: &Value) -> String {
    match v {
        Value::Text(text) | Value::Word(text) | Value::Float(_, text) => text.clone(),
        Value::Int(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Color(c) => format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b),
    }
}

/// `[mods]` keys: `enabled`, a list of folder names separated by commas.
fn mods_key(m: &mut Mods, key: &str, v: &Value) -> Result<(), Problem> {
    match key {
        "enabled" => m.enabled = mod_names(&want_text(v)?)?,
        _ => return Err(Problem::Unknown),
    }
    Ok(())
}

/// The mod names in `text`: commas separate them, blanks around them and repeats are dropped.
/// A name is a folder name: at most 48 bytes and no control characters. Whether the folder
/// exists is for the host to say (a mod that is not there is reported, not dropped here).
fn mod_names(text: &str) -> Result<Vec<String>, Problem> {
    let mut names: Vec<String> = Vec::new();
    for name in text.split(',').map(str::trim).filter(|n| !n.is_empty()) {
        let valid = name.len() <= 48 && !name.chars().any(char::is_control);
        if !valid {
            return Err(Problem::Invalid(format!("`{name}` is not a mod name")));
        }
        if !names.iter().any(|known| known == name) {
            names.push(name.to_string());
        }
    }
    Ok(names)
}

fn shell_integration_key(si: &mut ShellIntegration, key: &str, v: &Value) -> Result<(), Problem> {
    match key {
        "marks" => si.marks = want_bool(v)?,
        "notify_after_secs" => si.notify_after_secs = want_int(v, 0, 86_400)?,
        "editor" => si.editor = want_text(v)?,
        _ => return Err(Problem::Unknown),
    }
    Ok(())
}

/// `[profile.<name>]` keys: `command`, `cwd`, `icon`, `title`, `theme`.
fn profile_key(profile: &mut Profile, key: &str, v: &Value) -> Result<(), Problem> {
    match key {
        "command" => profile.command = want_text(v)?,
        "cwd" => profile.cwd = Some(want_text(v)?),
        "icon" => profile.icon = Some(want_text(v)?),
        "title" => profile.title = Some(want_text(v)?),
        "theme" => profile.theme = Some(want_text(v)?),
        _ => return Err(Problem::Unknown),
    }
    Ok(())
}

/// `[keys]`: `chord = action`, or `chord = none` to drop a default binding.
fn binding(keys: &mut KeyMap, key: &str, v: &Value) -> Result<(), Problem> {
    let chord = parse_chord(key).map_err(Problem::Invalid)?;
    let name = want_text(v)?;
    if name == "none" {
        keys.remove(&chord);
    } else {
        keys.insert(chord, parse_action(&name).map_err(Problem::Invalid)?);
    }
    Ok(())
}

/// Colour keys: `foreground`, `background`, `cursor`, `selection`, `palette0`..`palette15`.
fn color_key(overrides: &mut ColorOverrides, key: &str, v: &Value) -> Result<(), Problem> {
    let slot = match key {
        "foreground" => &mut overrides.foreground,
        "background" => &mut overrides.background,
        "cursor" => &mut overrides.cursor,
        "selection" => &mut overrides.selection,
        _ => match palette_index(key) {
            Some(i) => &mut overrides.palette[i],
            None => return Err(Problem::Unknown),
        },
    };
    *slot = Some(want_color(v)?);
    Ok(())
}

fn palette_index(key: &str) -> Option<usize> {
    let digits = key.strip_prefix("palette")?;
    if !all_digits(digits) {
        return None;
    }
    digits.parse::<usize>().ok().filter(|&i| i < 16)
}

/// Parses `ctrl+shift+t` and similar. Case-insensitive, modifiers in any order.
pub fn parse_chord(text: &str) -> Result<KeyChord, String> {
    let lower = text.to_ascii_lowercase();
    let parts: Vec<&str> = lower.split('+').map(str::trim).collect();
    let Some((key_part, modifiers)) = parts.split_last() else {
        return Err("empty key".into());
    };
    let (mut ctrl, mut alt, mut shift) = (false, false, false);
    for &modifier in modifiers {
        let flag = match modifier {
            "ctrl" => &mut ctrl,
            "alt" => &mut alt,
            "shift" => &mut shift,
            other => return Err(format!("unknown modifier `{other}`")),
        };
        if *flag {
            return Err(format!("modifier `{modifier}` repeated in `{text}`"));
        }
        *flag = true;
    }
    let key = parse_key_name(key_part).ok_or_else(|| format!("unknown key `{key_part}`"))?;
    Ok(KeyChord {
        ctrl,
        alt,
        shift,
        key,
    })
}

fn parse_key_name(name: &str) -> Option<KeyName> {
    let named = match name {
        "up" => KeyName::Up,
        "down" => KeyName::Down,
        "left" => KeyName::Left,
        "right" => KeyName::Right,
        "tab" => KeyName::Tab,
        "enter" => KeyName::Enter,
        "esc" | "escape" => KeyName::Escape,
        "space" => KeyName::Space,
        "backspace" => KeyName::Backspace,
        "home" => KeyName::Home,
        "end" => KeyName::End,
        "pageup" => KeyName::PageUp,
        "pagedown" => KeyName::PageDown,
        "insert" => KeyName::Insert,
        "delete" => KeyName::Delete,
        "plus" => KeyName::Plus,
        "minus" => KeyName::Minus,
        "comma" => KeyName::Comma,
        "period" => KeyName::Period,
        _ => return parse_char_or_function_key(name),
    };
    Some(named)
}

fn parse_char_or_function_key(name: &str) -> Option<KeyName> {
    let mut chars = name.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return (c.is_ascii_lowercase() || c.is_ascii_digit()).then_some(KeyName::Char(c));
    }
    let digits = name.strip_prefix('f').filter(|d| all_digits(d))?;
    let n: u8 = digits.parse().ok()?;
    (1..=24).contains(&n).then_some(KeyName::F(n))
}

fn parse_direction(name: &str) -> Option<Direction> {
    match name {
        "left" => Some(Direction::Left),
        "right" => Some(Direction::Right),
        "up" => Some(Direction::Up),
        "down" => Some(Direction::Down),
        _ => None,
    }
}

/// A single digit from 1 to 9 (the tab and profile numbers of the action names).
fn parse_tab_number(text: &str) -> Option<u8> {
    match text.as_bytes() {
        [d @ b'1'..=b'9'] => Some(d - b'0'),
        _ => None,
    }
}

/// Parses an action name such as `new_tab` or `focus_left`. The names mods use with
/// `rusty.action` are these too.
pub fn parse_action(name: &str) -> Result<Action, String> {
    let action = match name {
        "new_tab" => Action::NewTab,
        "close_tab" => Action::CloseTab,
        "close_pane" => Action::ClosePane,
        "next_tab" => Action::NextTab,
        "prev_tab" => Action::PrevTab,
        "move_tab_left" => Action::MoveTabLeft,
        "move_tab_right" => Action::MoveTabRight,
        "split_vertical" => Action::SplitVertical,
        "split_horizontal" => Action::SplitHorizontal,
        "toggle_zoom_pane" => Action::ToggleZoomPane,
        "copy" => Action::Copy,
        "paste" => Action::Paste,
        "search" => Action::Search,
        "open_settings" => Action::OpenSettings,
        "command_palette" => Action::CommandPalette,
        "toggle_quake" => Action::ToggleQuake,
        "font_increase" => Action::FontIncrease,
        "font_decrease" => Action::FontDecrease,
        "font_reset" => Action::FontReset,
        "scroll_page_up" => Action::ScrollPageUp,
        "scroll_page_down" => Action::ScrollPageDown,
        "scroll_to_top" => Action::ScrollToTop,
        "scroll_to_bottom" => Action::ScrollToBottom,
        "scroll_to_prev_prompt" => Action::ScrollToPrevPrompt,
        "scroll_to_next_prompt" => Action::ScrollToNextPrompt,
        "select_last_output" => Action::SelectLastOutput,
        "copy_last_output" => Action::CopyLastOutput,
        _ => {
            if let Some(n) = name.strip_prefix("select_tab_").and_then(parse_tab_number) {
                Action::SelectTab(n)
            } else if let Some(n) = name
                .strip_prefix("new_tab_profile_")
                .and_then(parse_tab_number)
            {
                Action::NewTabProfile(n)
            } else if let Some(d) = name.strip_prefix("focus_").and_then(parse_direction) {
                Action::Focus(d)
            } else if let Some(d) = name.strip_prefix("resize_").and_then(parse_direction) {
                Action::Resize(d)
            } else {
                return Err(format!("unknown action `{name}`"));
            }
        }
    };
    Ok(action)
}

/// Where the window goes when the quake key brings it down: at the top of the work area
/// `(x, y, w, h)`, centred, with the percents of its width and height `quake` asks for.
pub fn quake_rect((x, y, w, h): (i32, i32, i32, i32), quake: Quake) -> (i32, i32, i32, i32) {
    let part = |all: i32, percent: u32| (all * percent.min(100) as i32 / 100).max(1);
    let width = part(w, quake.width);
    (x + (w - width) / 2, y, width, part(h, quake.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses text that must be valid, and returns the config.
    fn ok(text: &str) -> Config {
        match parse(text) {
            Ok(config) => config,
            Err(errors) => panic!("unexpected errors: {errors:?}"),
        }
    }

    /// Parses text that must fail, and returns its first error.
    fn first_error(text: &str) -> ConfigError {
        let errors = parse(text).expect_err("text should be rejected");
        errors
            .into_iter()
            .find(ConfigError::is_error)
            .expect("an error entry")
    }

    fn chord(text: &str) -> KeyChord {
        parse_chord(text).expect("valid chord")
    }

    const SAMPLE: &str = r#"
# comentario
; outro comentario

[font]
family = "Fira \"Code\""
fallback = Consolas
size = 11.5

[window]
cols = 100   # colunas
rows = 40
padding = 0

[scrollback]
lines = 50000  ; inline

[cursor]
style = underline
blink = false

[themes.noite]
background = #101418
palette1 = #E06C75

[colors]
theme = "noite"
foreground = #D0D0D0 # direto

[keys]
ctrl+shift+n = new_tab
ctrl+shift+c = none
alt+shift+plus = split_vertical
alt+shift+minus = split_horizontal

[shell]
program = "pwsh.exe"
"#;

    #[test]
    fn full_sample_file_parses_without_diagnostics() {
        let (cfg, diags) = parse_report(SAMPLE);
        assert_eq!(diags, Vec::new());
        assert_eq!(cfg.font.family, "Fira \"Code\"");
        assert_eq!(cfg.font.fallback, "Consolas");
        assert_eq!(cfg.font.size, 11.5);
        assert_eq!(
            (cfg.window.cols, cfg.window.rows, cfg.window.padding),
            (100, 40, 0)
        );
        assert_eq!(cfg.scrollback.lines, 50_000);
        assert_eq!(cfg.cursor.style, CursorStyle::Underline);
        assert!(!cfg.cursor.blink);
        assert_eq!(cfg.colors.theme, "noite");
        assert_eq!(cfg.colors.background, Rgb::new(0x10, 0x14, 0x18));
        assert_eq!(cfg.colors.palette[1], Rgb::new(0xE0, 0x6C, 0x75));
        assert_eq!(cfg.colors.palette[0], Colors::default().palette[0]);
        assert_eq!(cfg.colors.foreground, Rgb::new(0xD0, 0xD0, 0xD0));
        assert_eq!(cfg.colors.cursor, Colors::default().cursor);
        assert_eq!(cfg.shell.program, "pwsh.exe");
        assert_eq!(cfg.action_for(&chord("ctrl+shift+n")), Some(Action::NewTab));
        assert_eq!(cfg.action_for(&chord("ctrl+shift+c")), None);
        assert_eq!(
            cfg.action_for(&chord("alt+shift+minus")),
            Some(Action::SplitHorizontal)
        );
    }

    #[test]
    fn example_file_documents_every_default() {
        let text = include_str!("../../config.example.ini");
        let (cfg, diags) = parse_report(text);
        assert_eq!(diags, Vec::new(), "the example must parse cleanly");
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn defaults_match_the_documented_values() {
        let cfg = Config::default();
        assert_eq!(cfg.font.family, "Cascadia Mono");
        assert_eq!(cfg.font.fallback, "Cascadia Code, Consolas");
        assert_eq!(cfg.font.size, 12.0);
        assert_eq!((cfg.window.cols, cfg.window.rows), (120, 30));
        assert_eq!(cfg.window.padding, 8);
        assert_eq!(cfg.window.icon, IconChoice::Rusted);
        assert_eq!(cfg.scrollback.lines, 10_000);
        assert_eq!(cfg.cursor.style, CursorStyle::Block);
        assert!(cfg.cursor.blink);
        assert_eq!(cfg.colors.theme, "rusty-dark");
        assert_eq!(cfg.colors.palette.len(), 16);
        assert_eq!(cfg.shell.program, "auto");
        assert!(cfg.shell.unix_tools && cfg.shell.unix_aliases && !cfg.shell.rusty_prompt);
        assert!(cfg.profiles.is_empty());
        assert_eq!(parse(""), Ok(Config::default()));
    }

    #[test]
    fn shell_section_keys_and_tab_actions() {
        let cfg = ok(
            "[shell]\nprogram = pwsh.exe\nunix_tools = false\nunix_aliases = false\nrusty_prompt = true\n",
        );
        assert_eq!(cfg.shell.program, "pwsh.exe");
        assert!(!cfg.shell.unix_tools && !cfg.shell.unix_aliases && cfg.shell.rusty_prompt);
        assert!(first_error("[shell]\nunix_tools = 3\n")
            .message
            .contains("true or false"));
        let defaults = Config::default();
        for n in 1..=9u8 {
            let select = chord(&format!("ctrl+alt+{n}"));
            assert_eq!(defaults.action_for(&select), Some(Action::SelectTab(n)));
            let profile = chord(&format!("ctrl+shift+{n}"));
            assert_eq!(
                defaults.action_for(&profile),
                Some(Action::NewTabProfile(n))
            );
        }
        assert_eq!(
            defaults.action_for(&chord("ctrl+shift+pageup")),
            Some(Action::MoveTabLeft)
        );
        let cfg = ok("[keys]\nf5 = select_tab_3\nf6 = new_tab_profile_9\n");
        assert_eq!(cfg.action_for(&chord("f5")), Some(Action::SelectTab(3)));
        assert_eq!(cfg.action_for(&chord("f6")), Some(Action::NewTabProfile(9)));
        for bad in [
            "select_tab_0",
            "select_tab_10",
            "select_tab_",
            "new_tab_profile_x",
        ] {
            assert!(first_error(&format!("[keys]\nf5 = {bad}\n"))
                .message
                .contains("unknown action"));
        }
    }

    #[test]
    fn profiles_keep_file_order_and_merge_repeated_sections() {
        let text = r#"
[profile.PowerShell 7]
command = "pwsh.exe -NoLogo"
cwd = "C:\\Users\\dev"
icon = forged
title = "pwsh"

[profile.cmd]
command = cmd.exe

[profile.PowerShell 7]
title = "PS 7"
"#;
        let (cfg, diags) = parse_report(text);
        assert_eq!(diags, Vec::new());
        let names: Vec<&str> = cfg.profiles.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["PowerShell 7", "cmd"]);
        let first = &cfg.profiles[0];
        assert_eq!(first.command, "pwsh.exe -NoLogo");
        assert_eq!(first.cwd.as_deref(), Some(r"C:\Users\dev"));
        assert_eq!(first.icon.as_deref(), Some("forged"));
        assert_eq!(first.title.as_deref(), Some("PS 7"));
        assert_eq!(cfg.profiles[1].cwd, None);
    }

    #[test]
    fn a_profile_theme_is_a_builtin_or_one_of_the_file_and_an_unknown_one_warns() {
        let (cfg, diags) = parse_report(
            "[themes.night]\nbackground = #010203\n\n[profile.a]\ncommand = cmd\ntheme = night\n\n\
             [profile.b]\ncommand = cmd\ntheme = campbell\n\n[profile.c]\ncommand = cmd\ntheme = nope\n\n\
             [profile.d]\ncommand = cmd\n",
        );
        let colors = |i: usize| cfg.profiles[i].colors.as_ref();
        assert_eq!(colors(0).unwrap().background, Rgb::new(1, 2, 3));
        assert_eq!(colors(0).unwrap().theme, "night");
        assert_eq!(colors(1), builtin_theme("campbell").as_ref());
        assert_eq!(colors(2), None);
        assert_eq!(colors(3), None);
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert!(diags[0]
            .message
            .contains("profile `c`: unknown theme `nope`"));
        // The window's own theme is untouched.
        assert_eq!(cfg.colors, Colors::default());
    }

    #[test]
    fn the_quake_key_is_the_chord_bound_to_its_action_and_none_by_default() {
        assert_eq!(Config::default().keys.chord_of(Action::ToggleQuake), None);
        let cfg = ok("[keys]\nctrl+alt+space = toggle_quake\n");
        assert_eq!(
            cfg.keys.chord_of(Action::ToggleQuake),
            Some(chord("ctrl+alt+space"))
        );
        // The top half of the work area, at its place on the screen.
        let half = Config::default().window.quake();
        assert_eq!(quake_rect((0, 0, 1920, 1040), half), (0, 0, 1920, 520));
        assert_eq!(
            quake_rect((-1280, 20, 1280, 700), half),
            (-1280, 20, 1280, 350)
        );
    }

    #[test]
    fn the_quake_place_is_set_in_the_window_section() {
        let cfg = ok("[window]\nquake_height = 40\nquake_width = 60\nquake_monitor = pointer\n");
        let quake = cfg.window.quake();
        assert_eq!(
            (quake.height, quake.width, quake.monitor),
            (40, 60, QuakeMonitor::Pointer)
        );
        // 60% of the width, centred; 40% of the height, from the top.
        assert_eq!(quake_rect((100, 20, 1000, 800), quake), (300, 20, 600, 320));
    }

    #[test]
    fn a_profile_without_a_command_warns_and_is_skipped() {
        let (cfg, diags) =
            parse_report("[profile.empty]\ntitle = x\n\n[profile.ok]\ncommand = cmd\n");
        assert!(cfg.profiles.iter().all(|p| p.name != "empty"));
        assert_eq!(cfg.profiles.len(), 1);
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].severity, Severity::Warning);
        assert_eq!(diags[0].line, 1);
        // An unknown key in a profile is a warning; a wrong value is an error.
        let (_, diags) = parse_report("[profile.a]\ncommand = cmd\ncolour = red\n");
        assert_eq!(diags.len(), 1);
        assert!(diags[0].message.contains("[profile.a]"));
        assert!(first_error("[profile.a]\ncommand = 3\n")
            .message
            .contains("expected text"));
        // Names must not be empty.
        assert!(!parse_report("[profile.]\ncommand = cmd\n").1.is_empty());
    }

    #[test]
    fn font_antialias_is_grayscale_unless_told() {
        assert_eq!(Config::default().font.antialias, Antialias::Grayscale);
        let mode = |text: &str| ok(&format!("[font]\nantialias = {text}\n")).font.antialias;
        assert_eq!(mode("grayscale"), Antialias::Grayscale);
        assert_eq!(mode("cleartype"), Antialias::ClearType);
        assert_eq!(mode("\"none\""), Antialias::Off);
        assert!(first_error("[font]\nantialias = blurry\n")
            .message
            .contains("expected grayscale, cleartype or none"));
    }

    #[test]
    fn mouse_section_sets_alternate_scroll_and_right_click() {
        let default = Config::default();
        assert!(default.mouse.alternate_scroll);
        assert_eq!(default.mouse.right_click, RightClick::Menu);
        assert!(
            !ok("[mouse]\nalternate_scroll = false\n")
                .mouse
                .alternate_scroll
        );
        assert!(first_error("[mouse]\nalternate_scroll = 3\n")
            .message
            .contains("true or false"));
        let click = |text: &str| {
            ok(&format!("[mouse]\nright_click = {text}\n"))
                .mouse
                .right_click
        };
        assert_eq!(click("paste"), RightClick::Paste);
        assert_eq!(click("none"), RightClick::Nothing);
        assert_eq!(click("\"copy_or_paste\""), RightClick::CopyOrPaste);
        assert_eq!(click("menu"), RightClick::Menu);
        assert!(first_error("[mouse]\nright_click = popup\n")
            .message
            .contains("expected menu, copy_or_paste, paste or none"));
    }

    #[test]
    fn clipboard_section_defaults_are_safe_and_overridable() {
        let c = Config::default().clipboard;
        assert!(c.smart_ctrl_c && c.ctrl_v_paste);
        assert!(c.osc52_write, "writing the clipboard is allowed by default");
        assert!(!c.osc52_read, "reading it is denied by default");
        assert_eq!(c.osc52_max_bytes, 1_000_000);
        let text = "[clipboard]\nsmart_ctrl_c = false\nctrl_v_paste = false\nosc52_write = false\nosc52_read = true\nosc52_max_bytes = 4096\n";
        let c = ok(text).clipboard;
        assert!(!c.smart_ctrl_c && !c.ctrl_v_paste && !c.osc52_write && c.osc52_read);
        assert_eq!(c.osc52_max_bytes, 4096);
        assert!(first_error("[clipboard]\nosc52_max_bytes = 0\n")
            .message
            .contains("out of range"));
        assert!(first_error("[clipboard]\nosc52_read = yes\n")
            .message
            .contains("true or false"));
    }

    #[test]
    fn mods_section_lists_names_once_and_rejects_bad_ones() {
        assert!(Config::default().mods.enabled.is_empty());
        let cfg = ok("[mods]\nenabled = \"clock, greeter,clock\"\n");
        assert_eq!(cfg.mods.enabled, ["clock", "greeter"]);
        assert!(ok("[mods]\nenabled = \"\"\n").mods.enabled.is_empty());
        let too_long = "x".repeat(49);
        let error = first_error(&format!("[mods]\nenabled = \"{too_long}\"\n"));
        assert!(error.message.contains("not a mod name"), "{error:?}");
    }

    #[test]
    fn a_mods_own_section_keeps_its_values_as_text() {
        let cfg = ok(
            "[mods.clock]\nformat = \"12h\"\nshow_seconds = false\nlevel = 3\n\
             ratio = 0.5\naccent = #E8743B\nlevel = 4\n[mods.git-branch]\nposition = left\n",
        );
        let of = |m: &str, k: &str| {
            let found = cfg.mod_settings.iter().find(|(a, b, _)| a == m && b == k);
            found.map(|(_, _, text)| text.as_str())
        };
        assert_eq!(of("clock", "format"), Some("12h"));
        assert_eq!(of("clock", "show_seconds"), Some("false"));
        assert_eq!(of("clock", "level"), Some("4"), "the last one wins");
        assert_eq!(of("clock", "ratio"), Some("0.5"));
        assert_eq!(of("clock", "accent"), Some("#e8743b"));
        assert_eq!(of("git-branch", "position"), Some("left"));
        assert_eq!(cfg.mod_settings.len(), 6);
    }

    #[test]
    fn shell_integration_section_defaults_and_keys() {
        let si = Config::default().shell_integration;
        assert!(si.marks && si.editor.is_empty());
        assert_eq!(si.notify_after_secs, 10);
        let text = "[shell_integration]\nmarks = false\nnotify_after_secs = 0\neditor = \"code -g {path}:{line}\"\n";
        let si = ok(text).shell_integration;
        assert!(!si.marks);
        assert_eq!(si.notify_after_secs, 0);
        assert_eq!(si.editor, "code -g {path}:{line}");
        assert!(
            first_error("[shell_integration]\nnotify_after_secs = 86401\n")
                .message
                .contains("out of range")
        );
        assert!(first_error("[shell_integration]\nmarks = 1\n")
            .message
            .contains("true or false"));
        // The prompt actions have names and default keys.
        let cfg = Config::default();
        for (key, action) in [
            ("ctrl+shift+up", Action::ScrollToPrevPrompt),
            ("ctrl+shift+down", Action::ScrollToNextPrompt),
            ("ctrl+shift+o", Action::CopyLastOutput),
        ] {
            assert_eq!(cfg.action_for(&chord(key)), Some(action), "{key}");
        }
        let cfg = ok("[keys]\nf5 = select_last_output\n");
        assert_eq!(cfg.action_for(&chord("f5")), Some(Action::SelectLastOutput));
    }

    #[test]
    fn copy_and_paste_have_the_windows_style_aliases() {
        let cfg = Config::default();
        assert_eq!(cfg.action_for(&chord("ctrl+insert")), Some(Action::Copy));
        assert_eq!(cfg.action_for(&chord("shift+insert")), Some(Action::Paste));
    }

    #[test]
    fn default_key_table_is_complete_and_valid() {
        let cfg = Config::default();
        assert_eq!(cfg.keys.len(), DEFAULT_KEYS.len());
        assert_eq!(cfg.action_for(&chord("ctrl+shift+t")), Some(Action::NewTab));
        assert_eq!(
            cfg.action_for(&chord("ctrl+shift+w")),
            Some(Action::ClosePane)
        );
        assert_eq!(
            cfg.action_for(&chord("alt+shift+plus")),
            Some(Action::SplitVertical)
        );
        assert_eq!(
            cfg.action_for(&chord("alt+shift+minus")),
            Some(Action::SplitHorizontal)
        );
        assert_eq!(
            cfg.action_for(&chord("alt+left")),
            Some(Action::Focus(Direction::Left))
        );
        assert_eq!(
            cfg.action_for(&chord("alt+shift+up")),
            Some(Action::Resize(Direction::Up))
        );
        assert_eq!(cfg.action_for(&chord("ctrl+tab")), Some(Action::NextTab));
        assert_eq!(
            cfg.action_for(&chord("ctrl+shift+tab")),
            Some(Action::PrevTab)
        );
        assert_eq!(cfg.action_for(&chord("ctrl+shift+c")), Some(Action::Copy));
        assert_eq!(cfg.action_for(&chord("ctrl+shift+v")), Some(Action::Paste));
        assert_eq!(cfg.action_for(&chord("ctrl+shift+f")), Some(Action::Search));
        assert_eq!(
            cfg.action_for(&chord("ctrl+plus")),
            Some(Action::FontIncrease)
        );
        assert_eq!(
            cfg.action_for(&chord("ctrl+minus")),
            Some(Action::FontDecrease)
        );
        assert_eq!(cfg.action_for(&chord("ctrl+0")), Some(Action::FontReset));
        assert_eq!(
            cfg.action_for(&chord("shift+pageup")),
            Some(Action::ScrollPageUp)
        );
        assert_eq!(
            cfg.action_for(&chord("shift+pagedown")),
            Some(Action::ScrollPageDown)
        );
        assert_eq!(
            cfg.action_for(&chord("ctrl+shift+home")),
            Some(Action::ScrollToTop)
        );
        assert_eq!(
            cfg.action_for(&chord("ctrl+shift+end")),
            Some(Action::ScrollToBottom)
        );
        assert_eq!(cfg.action_for(&chord("ctrl+x")), None);
    }

    #[test]
    fn comments_blank_lines_crlf_and_bom_are_accepted() {
        let text = "\u{feff}# top\r\n\r\n[font]\r\n; note\r\nsize = 13 # trailing\r\n";
        let (cfg, diags) = parse_report(text);
        assert_eq!(diags, Vec::new());
        assert_eq!(cfg.font.size, 13.0);
    }

    #[test]
    fn strings_support_escapes() {
        let cfg = ok("[shell]\nprogram = \"a\\tb\\\\c\\\"d\\n\"\n");
        assert_eq!(cfg.shell.program, "a\tb\\c\"d\n");
        assert_eq!(ok("[font]\nfamily = \"\"\n").font.family, "");
        assert_eq!(ok("[font]\nfamily = \"x\" ; c\n").font.family, "x");
    }

    #[test]
    fn numbers_and_booleans_are_typed() {
        let cfg = ok("[font]\nsize = 9\n[cursor]\nblink = false\n");
        assert_eq!(cfg.font.size, 9.0);
        assert!(!cfg.cursor.blink);
        assert_eq!(ok("[font]\nsize = 10.25\n").font.size, 10.25);
    }

    #[test]
    fn error_bad_line_reports_its_line_number() {
        let error = first_error("[font]\nsize = 12\nthis is not valid\n");
        assert_eq!(error.line, 3);
        assert!(error.message.contains("key = value"));
    }

    #[test]
    fn error_unterminated_string() {
        let error = first_error("[font]\nsize = 12\nfamily = \"Cascadia\n");
        assert_eq!(error.line, 3);
        assert!(error.message.contains("unterminated string"));
    }

    #[test]
    fn error_invalid_escape_and_trailing_backslash() {
        assert!(first_error("[font]\nfamily = \"a\\qb\"\n")
            .message
            .contains("invalid escape"));
        assert!(first_error("[font]\nfamily = \"a\\")
            .message
            .contains("unterminated"));
    }

    #[test]
    fn error_bad_color() {
        let error = first_error("[colors]\nforeground = #ggg\n");
        assert_eq!(error.line, 2);
        assert!(error.message.contains("invalid color"));
        assert!(first_error("[colors]\nbackground = #fff\n")
            .message
            .contains("#rrggbb"));
        assert!(first_error("[colors]\ncursor = #12345g\n")
            .message
            .contains("invalid color"));
        assert!(first_error("[colors]\nselection = 1ab2c3\n")
            .message
            .contains("expected a #rrggbb color, found a word"));
    }

    #[test]
    fn graphics_section_is_read_with_its_bounds() {
        let cfg = Config::default();
        assert!(cfg.graphics.enabled);
        assert_eq!(cfg.graphics.memory_mb, 32);
        let cfg = ok("[graphics]\nenabled = false\nmemory_mb = 256\n");
        assert!(!cfg.graphics.enabled);
        assert_eq!(cfg.graphics.memory_mb, 256);
        assert_eq!(ok("[graphics]\nmemory_mb = 4\n").graphics.memory_mb, 4);
        assert!(first_error("[graphics]\nmemory_mb = 3\n")
            .message
            .contains("out of range 4..=256"));
        assert!(first_error("[graphics]\nmemory_mb = 257\n")
            .message
            .contains("out of range 4..=256"));
        assert!(first_error("[graphics]\nenabled = maybe\n")
            .message
            .contains("expected"));
    }

    #[test]
    fn graphics_logo_is_auto_image_or_text() {
        assert_eq!(Config::default().graphics.logo, LogoMode::Auto);
        assert_eq!(
            ok("[graphics]\nlogo = auto\n").graphics.logo,
            LogoMode::Auto
        );
        assert_eq!(
            ok("[graphics]\nlogo = image\n").graphics.logo,
            LogoMode::Image
        );
        assert_eq!(
            ok("[graphics]\nlogo = text\n").graphics.logo,
            LogoMode::Text
        );
        // Only the word matters; the other graphics keys keep their values.
        let cfg = ok("[graphics]\nlogo = text\nmemory_mb = 8\n");
        assert_eq!(
            (cfg.graphics.logo, cfg.graphics.memory_mb),
            (LogoMode::Text, 8)
        );
        let err = first_error("[graphics]\nlogo = wavy\n");
        assert!(
            err.message.contains("unknown logo `wavy`"),
            "{}",
            err.message
        );
        assert!(err.message.contains("expected auto, image or text"));
        assert!(first_error("[graphics]\nlogo = 1\n")
            .message
            .contains("expected"));
    }

    #[test]
    fn error_bad_integers() {
        let error = first_error("[window]\ncols = 12x\n");
        assert_eq!(error.line, 2);
        assert!(error.message.contains("expected an integer, found a word"));
        assert!(first_error("[window]\ncols = 1.5\n")
            .message
            .contains("expected an integer, found a number"));
        assert!(first_error("[window]\ncols = 99999999999999999999999\n")
            .message
            .contains("out of range"));
        assert!(first_error("[window]\ncols = 5\n")
            .message
            .contains("out of range 10..=1000"));
        assert!(first_error("[scrollback]\nlines = -1\n")
            .message
            .contains("out of range"));
    }

    #[test]
    fn error_bad_float_and_bool_and_cursor_style() {
        assert!(first_error("[font]\nsize = 3\n")
            .message
            .contains("out of range"));
        assert!(first_error("[font]\nsize = big\n")
            .message
            .contains("expected a number"));
        assert!(first_error("[cursor]\nblink = yes\n")
            .message
            .contains("expected true or false, found a word"));
        assert!(first_error("[cursor]\nstyle = wavy\n")
            .message
            .contains("unknown cursor style `wavy`"));
    }

    #[test]
    fn error_unknown_action_and_bad_chords() {
        let error = first_error("[keys]\nctrl+shift+x = explode\n");
        assert_eq!(error.line, 2);
        assert!(error.message.contains("unknown action `explode`"));
        assert!(first_error("[keys]\nhyper+x = copy\n")
            .message
            .contains("unknown modifier `hyper`"));
        assert!(first_error("[keys]\nctrl+shift+f99 = copy\n")
            .message
            .contains("unknown key `f99`"));
        assert!(first_error("[keys]\nctrl+ctrl+t = copy\n")
            .message
            .contains("repeated"));
        assert!(first_error("[keys]\nctrl+t = focus_diagonal\n")
            .message
            .contains("unknown action"));
    }

    #[test]
    fn error_trailing_text_missing_value_and_headers() {
        let error = first_error("[font]\nsize = 12 trailing\n");
        assert_eq!(error.line, 2);
        assert!(error.message.contains("unexpected text after value"));
        assert!(first_error("[font]\nfamily = \n")
            .message
            .contains("missing value"));
        assert!(first_error("[font]\n= 3\n").message.contains("missing key"));
        assert!(first_error("[font\nsize = 12\n")
            .message
            .contains("unterminated section header"));
        assert!(first_error("[font] junk\n")
            .message
            .contains("after section header"));
    }

    #[test]
    fn error_entries_are_all_reported_with_lines() {
        let errors = parse("[font]\nsize = big\n[window]\ncols = x\n").unwrap_err();
        let lines: Vec<usize> = errors.iter().map(|e| e.line).collect();
        assert_eq!(lines, vec![2, 4]);
        assert!(errors.iter().all(ConfigError::is_error));
        assert!(errors[0].to_string().starts_with("line 2: error: "));
    }

    #[test]
    fn unknown_sections_and_keys_are_warnings_only() {
        let text =
            "key = 1\n[bogus]\nx = 1\n[font]\ncolour = #ffffff\nunknown = 3\n[window]\ncols = 80\n";
        let (cfg, diags) = parse_report(text);
        assert_eq!(cfg.window.cols, 80);
        let warnings: Vec<(usize, Severity)> = diags.iter().map(|d| (d.line, d.severity)).collect();
        assert_eq!(
            warnings,
            vec![
                (1, Severity::Warning),
                (2, Severity::Warning),
                (5, Severity::Warning),
                (6, Severity::Warning),
            ]
        );
        assert!(parse(text).is_ok());
    }

    #[test]
    fn unknown_palette_index_and_theme_headers_are_warnings() {
        let text = "[colors]\npalette16 = #000000\n[themes]\n[themes.]\n[themes.a.b]\n";
        let (_, diags) = parse_report(text);
        assert_eq!(diags.len(), 4);
        assert!(diags.iter().all(|d| d.severity == Severity::Warning));
    }

    #[test]
    fn named_theme_overrides_defaults_and_direct_colors_win() {
        let text = "[themes.noite]\nbackground = #101418\npalette1 = #E06C75\n\
                    [colors]\ntheme = \"noite\"\nforeground = #ABCDEF\n";
        let cfg = ok(text);
        assert_eq!(cfg.colors.theme, "noite");
        assert_eq!(cfg.colors.background, Rgb::new(0x10, 0x14, 0x18));
        assert_eq!(cfg.colors.palette[1], Rgb::new(0xE0, 0x6C, 0x75));
        assert_eq!(cfg.colors.palette[0], Colors::default().palette[0]);
        assert_eq!(cfg.colors.foreground, Rgb::new(0xAB, 0xCD, 0xEF));
    }

    #[test]
    fn theme_defined_but_not_selected_has_no_effect() {
        let cfg = ok("[themes.noite]\nbackground = #000000\n");
        assert_eq!(cfg.colors, Colors::default());
    }

    #[test]
    fn user_theme_named_like_the_builtin_overrides_it() {
        let cfg = ok("[themes.rusty-dark]\nbackground = #000000\n");
        assert_eq!(cfg.colors.background, Rgb::new(0, 0, 0));
        assert_eq!(cfg.colors.palette, Colors::default().palette);
    }

    #[test]
    fn builtin_themes_are_selectable_by_name() {
        let colors = |name: &str| ok(&format!("[colors]\ntheme = \"{name}\"\n")).colors;
        assert_eq!(colors("rusty-dark"), Colors::default());
        let light = colors("Rusty Light");
        assert_eq!(light.theme, "rusty-light");
        assert_eq!(light.background, Rgb::new(0xFA, 0xFA, 0xF8));
        assert_eq!(light.cursor, Rgb::new(0xC4, 0x52, 0x1A));
        let campbell = colors("campbell");
        assert_eq!(campbell.background, Rgb::new(0x0C, 0x0C, 0x0C));
        assert_eq!(campbell.palette[1], Rgb::new(0xC5, 0x0F, 0x1F));
        // Direct colours still win over the theme.
        let cfg = ok("[colors]\ntheme = campbell\nbackground = #111111\n");
        assert_eq!(cfg.colors.background, Rgb::new(0x11, 0x11, 0x11));
        assert_eq!(cfg.colors.foreground, Rgb::new(0xCC, 0xCC, 0xCC));
    }

    #[test]
    fn settings_ui_is_the_modal_unless_the_window_is_asked_for() {
        assert_eq!(Config::default().window.settings_ui, SettingsUi::Modal);
        let window = ok("[window]\nsettings_ui = window\n").window;
        assert_eq!(window.settings_ui, SettingsUi::Window);
        assert!(first_error("[window]\nsettings_ui = tab\n")
            .message
            .contains("expected modal or window"));
    }

    #[test]
    fn icon_setting_and_open_settings_binding() {
        assert_eq!(
            ok("[window]\nicon = forged\n").window.icon,
            IconChoice::Forged
        );
        assert_eq!(
            ok("[window]\nicon = \"rusted\"\n").window.icon,
            IconChoice::Rusted
        );
        assert!(first_error("[window]\nicon = gold\n")
            .message
            .contains("expected rusted or forged"));
        assert_eq!(
            Config::default().action_for(&chord("ctrl+comma")),
            Some(Action::OpenSettings)
        );
    }

    #[test]
    fn unknown_theme_warns_and_uses_the_builtin_palette() {
        let (cfg, diags) = parse_report("[colors]\ntheme = \"nope\"\n");
        assert_eq!(diags.len(), 1);
        assert_eq!(diags[0].severity, Severity::Warning);
        assert_eq!(diags[0].line, 2);
        assert!(diags[0].message.contains("nope"));
        assert_eq!(cfg.colors.palette, Colors::default().palette);
        assert!(parse("[colors]\ntheme = \"nope\"\n").is_ok());
    }

    #[test]
    fn chords_parse_regardless_of_case_and_modifier_order() {
        let expected = KeyChord {
            ctrl: true,
            alt: false,
            shift: true,
            key: KeyName::Char('t'),
        };
        assert_eq!(parse_chord("ctrl+shift+t"), Ok(expected));
        assert_eq!(parse_chord("Shift+Ctrl+T"), Ok(expected));
        assert_eq!(
            parse_chord("alt+shift+plus"),
            Ok(KeyChord {
                ctrl: false,
                alt: true,
                shift: true,
                key: KeyName::Plus,
            })
        );
        assert_eq!(chord("ctrl+shift+f12").key, KeyName::F(12));
        assert_eq!(chord("f24").key, KeyName::F(24));
        assert_eq!(chord("f1").key, KeyName::F(1));
        assert_eq!(chord("f").key, KeyName::Char('f'));
        assert_eq!(chord("alt+left").key, KeyName::Left);
        assert_eq!(chord("ctrl+0").key, KeyName::Char('0'));
        assert_eq!(chord("ctrl+minus").key, KeyName::Minus);
        assert_eq!(chord("ctrl+pagedown").key, KeyName::PageDown);
        assert_eq!(chord("ctrl+esc").key, KeyName::Escape);
    }

    #[test]
    fn invalid_chords_are_rejected() {
        for bad in [
            "",
            "ctrl+",
            "hyper+t",
            "ctrl+ctrl+t",
            "f25",
            "f0",
            "ctrl+shift+ß",
            "ctrl+t?",
            "ctrl",
            "ctrl++t",
        ] {
            assert!(parse_chord(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn action_names_parse_and_unknown_ones_fail() {
        assert_eq!(parse_action("focus_up"), Ok(Action::Focus(Direction::Up)));
        assert_eq!(
            parse_action("resize_left"),
            Ok(Action::Resize(Direction::Left))
        );
        assert_eq!(parse_action("split_vertical"), Ok(Action::SplitVertical));
        assert_eq!(parse_action("move_tab_right"), Ok(Action::MoveTabRight));
        assert_eq!(parse_action("font_reset"), Ok(Action::FontReset));
        assert!(parse_action("explode").is_err());
        assert!(parse_action("focus_diagonal").is_err());
        assert!(parse_action("").is_err());
    }

    #[test]
    fn none_removes_a_default_binding() {
        let cfg = ok("[keys]\nctrl+shift+c = none\nctrl+shift+x = search\n");
        assert_eq!(cfg.action_for(&chord("ctrl+shift+c")), None);
        assert_eq!(cfg.action_for(&chord("ctrl+shift+x")), Some(Action::Search));
        assert_eq!(cfg.keys.len(), DEFAULT_KEYS.len());
    }

    #[test]
    fn later_binding_replaces_the_earlier_one() {
        let cfg = ok("[keys]\nctrl+shift+t = copy\nctrl+shift+t = paste\n");
        assert_eq!(cfg.action_for(&chord("ctrl+shift+t")), Some(Action::Paste));
    }

    #[test]
    fn reload_keeps_previous_config_on_error() {
        let prev = ok("[window]\ncols = 100\n");
        let (kept, errors) = reload(&prev, "[window]\ncols = 100\nrows = nope\n");
        assert_eq!(kept, prev);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].is_error());
        assert_eq!(errors[0].line, 3);
    }

    #[test]
    fn reload_applies_valid_text_and_returns_warnings() {
        let prev = Config::default();
        let (next, warnings) = reload(&prev, "[bogus]\n[window]\ncols = 80\n");
        assert_eq!(next.window.cols, 80);
        assert_eq!(warnings.len(), 1);
        assert!(!warnings[0].is_error());
        assert_eq!(warnings[0].line, 1);
    }

    /// The hand-written decimal parser replaces `str::parse::<f64>`: it must agree bit for bit
    /// on everything up to 15 significant digits, and stay within an ulp or two beyond that.
    #[test]
    fn decimal_parser_matches_the_standard_one() {
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for case in 0..20_000 {
            let digits = 1 + (next() % 15) as usize;
            let whole_len = (next() % (digits as u64 + 1)) as usize;
            let mut token = String::new();
            if next() % 4 == 0 {
                token.push('-');
            }
            for i in 0..digits {
                if i == whole_len.max(1) {
                    token.push('.');
                }
                token.push(char::from(b'0' + (next() % 10) as u8));
            }
            let want: f64 = token.parse().unwrap();
            assert_eq!(
                parse_decimal(&token).to_bits(),
                want.to_bits(),
                "{case}: {token}"
            );
        }
        for token in ["0.5", "-0.0", "4.0", "99.999999999999", "0.000001"] {
            if is_decimal(token) {
                let want: f64 = token.parse().unwrap();
                assert_eq!(parse_decimal(token).to_bits(), want.to_bits(), "{token}");
            }
        }
        // Longer tokens: never off by more than a relative 1e-14.
        for token in [
            "12.3456789012345678901",
            "3.99999999999999999999",
            "123456789012345678901234.5",
            "0.0000000000000000000000000001",
        ] {
            let want: f64 = token.parse().unwrap();
            let got = parse_decimal(token);
            assert!(
                (got - want).abs() <= want.abs() * 1e-14,
                "{token}: {got} vs {want}"
            );
        }
        assert_eq!(parse_decimal("3.99999999999999999999"), 4.0);
    }

    #[test]
    fn decimal_text_is_normalised_like_float_display() {
        for (token, text) in [
            ("007.50", "7.5"),
            ("3.0", "3"),
            ("-0.0", "-0"),
            ("0.25", "0.25"),
            ("-12.340", "-12.34"),
            ("0.000001", "0.000001"),
        ] {
            assert_eq!(normalize_decimal(token), text, "{token}");
            assert_eq!(
                normalize_decimal(token),
                parse_decimal(token).to_string(),
                "{token}"
            );
        }
    }

    #[test]
    fn float_out_of_range_message_names_the_value_and_the_range() {
        let message = |text: &str| first_error(text).message;
        assert_eq!(
            message("[font]\nsize = 3.50\n"),
            "`size`: 3.5 is out of range 4..=100"
        );
        assert_eq!(
            message("[font]\nsize = 100.25\n"),
            "`size`: 100.25 is out of range 4..=100"
        );
        assert_eq!(
            message("[font]\nsize = -0.0\n"),
            "`size`: -0 is out of range 4..=100"
        );
        assert_eq!(
            message("[font]\nsize = 101\n"),
            "`size`: 101 is out of range 4..=100"
        );
    }

    #[test]
    fn key_map_behaves_like_a_sorted_map() {
        let mut map = KeyMap::default();
        assert!(map.is_empty());
        let chords = ["ctrl+t", "f5", "alt+left", "ctrl+shift+c", "f1"].map(chord);
        for (i, c) in chords.iter().enumerate() {
            let action = if i % 2 == 0 {
                Action::Copy
            } else {
                Action::Paste
            };
            assert_eq!(map.insert(*c, action), None);
        }
        assert_eq!(map.len(), 5);
        assert_eq!(map.insert(chords[1], Action::Copy), Some(Action::Paste));
        assert_eq!(map.get(&chords[1]), Some(&Action::Copy));
        assert!(map.contains_key(&chords[3]));
        // Iteration is in chord order, whatever the insertion order was.
        let order: Vec<KeyChord> = map.iter().map(|(c, _)| *c).collect();
        let mut sorted = chords.to_vec();
        sorted.sort();
        assert_eq!(order, sorted);
        assert_eq!((&map).into_iter().count(), 5);
        assert_eq!(map.remove(&chords[3]), Some(Action::Paste));
        assert_eq!(map.remove(&chords[3]), None);
        assert!(!map.contains_key(&chords[3]));
        assert_eq!(map.get(&chords[3]), None);
        assert_eq!(map.len(), 4);
        assert_eq!(map.clone(), map);
    }

    #[test]
    fn arbitrary_text_never_panics_and_rejections_agree() {
        const PIECES: &[&str] = &[
            "[",
            "]",
            "=",
            "\"",
            "\\",
            "#",
            ";",
            "+",
            " ",
            "\n",
            "\r\n",
            "ctrl",
            "shift",
            "t",
            "f12",
            "#ff00aa",
            "#zz",
            "1",
            "-",
            ".",
            "1.5",
            "true",
            "palette3",
            "themes.x",
            "é",
            "\u{feff}",
            "none",
            "new_tab",
            "font",
            "size",
            "\t",
            "[font]",
            "[keys]",
            "[colors]",
            "[themes.a]",
            "theme",
            "ctrl+shift+c = none\n",
            "size = 12\n",
            "cols = 9999\n",
        ];
        let mut seed = 0x1234_5678_9abc_def1_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..4000 {
            let mut text = String::new();
            for _ in 0..next() % 40 {
                let piece = PIECES[(next() % PIECES.len() as u64) as usize];
                text.push_str(piece);
            }
            let (cfg, diags) = parse_report(&text);
            let fatal = diags.iter().any(ConfigError::is_error);
            assert_eq!(parse(&text).is_err(), fatal, "{text:?}");
            let (reloaded, _) = reload(&Config::default(), &text);
            if fatal {
                assert_eq!(reloaded, Config::default(), "{text:?}");
            }
            assert!(cfg.font.size.is_finite(), "{text:?}");
            assert!(diags.iter().all(|d| d.line >= 1), "{text:?}");
        }
    }
}
