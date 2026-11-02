//! The settings schema: every key `config.rs` understands, with its type, default, Portuguese
//! label and description. The TUI is driven entirely by this table; `tests/settings_sync.rs`
//! checks that it agrees with `config.rs` and `config.example.ini`.
//!
//! Values travel as *plain text* (unquoted, unescaped, canonical): `12`, `true`, `block`,
//! `#e8743b`, `Cascadia Mono`. [`Setting::literal`] turns plain text into what is written to the
//! INI file, and [`Setting::validate`] checks and canonicalises user input.

use crate::core::config::Rgb;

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
    /// Key bindings.
    Keys,
    /// Shell program.
    Shell,
}

impl Category {
    /// Every category, in sidebar order.
    pub const ALL: [Category; 8] = [
        Category::Theme,
        Category::Palette,
        Category::Font,
        Category::Cursor,
        Category::Window,
        Category::Scrollback,
        Category::Keys,
        Category::Shell,
    ];

    /// Portuguese name.
    pub fn label(self) -> &'static str {
        match self {
            Category::Theme => "Tema e cores",
            Category::Palette => "Paleta ANSI",
            Category::Font => "Fonte",
            Category::Cursor => "Cursor",
            Category::Window => "Janela",
            Category::Scrollback => "Rolagem",
            Category::Keys => "Atalhos",
            Category::Shell => "Shell",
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
            Category::Keys => '◇',
            Category::Shell => '›',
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
    /// Portuguese phrase, for "Aplica ...".
    pub fn label(self) -> &'static str {
        match self {
            Apply::Live => "na hora",
            Apply::NewWindow => "em novas janelas",
            Apply::NewTab => "em novas abas",
            Apply::NewPane => "em novos painéis",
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
    /// One of a few words: `(value, Portuguese label)`.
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
/// the default chord, or is empty when the action has none.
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
    ("block", "Bloco"),
    ("bar", "Barra"),
    ("underline", "Sublinhado"),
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
        "Uma das 16 cores ANSI. Tem prioridade sobre o tema.",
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
pub const SETTINGS: &[Setting] = &[
    setting(
        "colors",
        "theme",
        Kind::Theme,
        "campbell",
        "Tema",
        "Conjunto de cores do terminal. Enter abre o seletor com pré-visualização.",
        Category::Theme,
        Apply::Live,
    ),
    color(
        "foreground",
        "#cccccc",
        "Texto",
        "Cor padrão do texto. Tem prioridade sobre o tema.",
        Category::Theme,
    ),
    color(
        "background",
        "#0c0c0c",
        "Fundo",
        "Cor de fundo do terminal. Tem prioridade sobre o tema.",
        Category::Theme,
    ),
    color(
        "cursor",
        "#ffffff",
        "Cor do cursor",
        "Cor do cursor de texto. Tem prioridade sobre o tema.",
        Category::Theme,
    ),
    color(
        "selection",
        "#264f78",
        "Cor da seleção",
        "Fundo do texto selecionado. Tem prioridade sobre o tema.",
        Category::Theme,
    ),
    palette("palette0", "#0c0c0c", "0 · Preto"),
    palette("palette1", "#c50f1f", "1 · Vermelho"),
    palette("palette2", "#13a10e", "2 · Verde"),
    palette("palette3", "#c19c00", "3 · Amarelo"),
    palette("palette4", "#0037da", "4 · Azul"),
    palette("palette5", "#881798", "5 · Magenta"),
    palette("palette6", "#3a96dd", "6 · Ciano"),
    palette("palette7", "#cccccc", "7 · Branco"),
    palette("palette8", "#767676", "8 · Preto brilhante"),
    palette("palette9", "#e74856", "9 · Vermelho brilhante"),
    palette("palette10", "#16c60c", "10 · Verde brilhante"),
    palette("palette11", "#f9f1a5", "11 · Amarelo brilhante"),
    palette("palette12", "#3b78ff", "12 · Azul brilhante"),
    palette("palette13", "#b4009e", "13 · Magenta brilhante"),
    palette("palette14", "#61d6d6", "14 · Ciano brilhante"),
    palette("palette15", "#f2f2f2", "15 · Branco brilhante"),
    setting(
        "font",
        "family",
        Kind::Font,
        "Cascadia Mono",
        "Família",
        "Fonte preferida. Se não estiver instalada, usa a alternativa.",
        Category::Font,
        Apply::Live,
    ),
    setting(
        "font",
        "fallback",
        Kind::Font,
        "Consolas",
        "Alternativa",
        "Fonte usada quando a preferida não está instalada.",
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
        "Tamanho",
        "Tamanho do texto em pontos, de 4 a 100.",
        Category::Font,
        Apply::Live,
    ),
    setting(
        "cursor",
        "style",
        Kind::Choice(CURSOR_STYLES),
        "block",
        "Formato",
        "Bloco, barra vertical ou sublinhado.",
        Category::Cursor,
        Apply::Live,
    ),
    setting(
        "cursor",
        "blink",
        Kind::Bool,
        "true",
        "Piscar",
        "Liga ou desliga o piscar do cursor.",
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
            unit: "colunas",
        },
        "120",
        "Colunas",
        "Largura inicial da janela, em colunas (10 a 1000).",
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
            unit: "linhas",
        },
        "30",
        "Linhas",
        "Altura inicial da janela, em linhas (2 a 500).",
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
        "4",
        "Margem interna",
        "Espaço entre a borda da janela e o texto, em pixels (0 a 100).",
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
            unit: "linhas",
        },
        "10000",
        "Histórico",
        "Linhas guardadas acima da tela. 0 desliga o histórico.",
        Category::Scrollback,
        Apply::NewTab,
    ),
    chord(
        "new_tab",
        "ctrl+shift+t",
        "Nova aba",
        "Abre uma aba nova com o shell configurado.",
    ),
    chord("close_tab", "", "Fechar aba", "Fecha a aba ativa."),
    chord(
        "close_pane",
        "ctrl+shift+w",
        "Fechar painel",
        "Fecha o painel com foco (e a aba, se for o último).",
    ),
    chord(
        "next_tab",
        "ctrl+tab",
        "Próxima aba",
        "Ativa a aba seguinte.",
    ),
    chord(
        "prev_tab",
        "ctrl+shift+tab",
        "Aba anterior",
        "Ativa a aba anterior.",
    ),
    chord(
        "move_tab_left",
        "",
        "Mover aba à esquerda",
        "Troca a aba ativa de lugar com a da esquerda.",
    ),
    chord(
        "move_tab_right",
        "",
        "Mover aba à direita",
        "Troca a aba ativa de lugar com a da direita.",
    ),
    chord(
        "split_vertical",
        "alt+shift+plus",
        "Dividir lado a lado",
        "Divide o painel com uma divisória vertical.",
    ),
    chord(
        "split_horizontal",
        "alt+shift+minus",
        "Dividir um sobre o outro",
        "Divide o painel com uma divisória horizontal.",
    ),
    chord(
        "focus_left",
        "alt+left",
        "Foco: painel à esquerda",
        "Move o foco para o painel da esquerda.",
    ),
    chord(
        "focus_right",
        "alt+right",
        "Foco: painel à direita",
        "Move o foco para o painel da direita.",
    ),
    chord(
        "focus_up",
        "alt+up",
        "Foco: painel acima",
        "Move o foco para o painel de cima.",
    ),
    chord(
        "focus_down",
        "alt+down",
        "Foco: painel abaixo",
        "Move o foco para o painel de baixo.",
    ),
    chord(
        "resize_left",
        "alt+shift+left",
        "Redimensionar para a esquerda",
        "Move a borda do painel com foco para a esquerda.",
    ),
    chord(
        "resize_right",
        "alt+shift+right",
        "Redimensionar para a direita",
        "Move a borda do painel com foco para a direita.",
    ),
    chord(
        "resize_up",
        "alt+shift+up",
        "Redimensionar para cima",
        "Move a borda do painel com foco para cima.",
    ),
    chord(
        "resize_down",
        "alt+shift+down",
        "Redimensionar para baixo",
        "Move a borda do painel com foco para baixo.",
    ),
    chord(
        "copy",
        "ctrl+shift+c",
        "Copiar",
        "Copia a seleção para a área de transferência.",
    ),
    chord(
        "paste",
        "ctrl+shift+v",
        "Colar",
        "Cola o conteúdo da área de transferência.",
    ),
    chord(
        "search",
        "ctrl+shift+f",
        "Buscar",
        "Abre a caixa de busca no histórico.",
    ),
    chord(
        "font_increase",
        "ctrl+plus",
        "Aumentar fonte",
        "Aumenta o tamanho do texto.",
    ),
    chord(
        "font_decrease",
        "ctrl+minus",
        "Diminuir fonte",
        "Diminui o tamanho do texto.",
    ),
    chord(
        "font_reset",
        "ctrl+0",
        "Fonte no tamanho padrão",
        "Volta ao tamanho de fonte configurado.",
    ),
    chord(
        "scroll_page_up",
        "shift+pageup",
        "Rolar uma página para cima",
        "Mostra a página anterior do histórico.",
    ),
    chord(
        "scroll_page_down",
        "shift+pagedown",
        "Rolar uma página para baixo",
        "Mostra a página seguinte do histórico.",
    ),
    chord(
        "scroll_to_top",
        "ctrl+shift+home",
        "Ir ao início do histórico",
        "Rola até a linha mais antiga.",
    ),
    chord(
        "scroll_to_bottom",
        "ctrl+shift+end",
        "Ir ao fim do histórico",
        "Volta para a tela ao vivo.",
    ),
    setting(
        "shell",
        "program",
        Kind::Text,
        "cmd.exe",
        "Programa",
        "Linha de comando iniciada em cada painel novo (por exemplo pwsh.exe).",
        Category::Shell,
        Apply::NewPane,
    ),
];

impl Setting {
    /// True for the key-binding rows.
    pub fn is_chord(&self) -> bool {
        matches!(self.kind, Kind::Chord { .. })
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

    /// Checks `input` against the kind and returns the canonical plain text, or a Portuguese
    /// message for the user.
    pub fn validate(&self, input: &str) -> Result<String, String> {
        let input = input.trim();
        match self.kind {
            Kind::Bool => match input {
                "true" | "false" => Ok(input.to_string()),
                _ => Err("use ligado ou desligado".into()),
            },
            Kind::Int { min, max, .. } => validate_int(input, min, max),
            Kind::Float { min, max, .. } => validate_float(input, min, max),
            Kind::Choice(options) => options
                .iter()
                .find(|(value, _)| *value == input)
                .map(|(value, _)| value.to_string())
                .ok_or_else(|| "opção desconhecida".to_string()),
            Kind::Color => parse_hex(input)
                .map(hex)
                .ok_or_else(|| "use o formato #rrggbb".to_string()),
            Kind::Theme | Kind::Font | Kind::Text => {
                if input.is_empty() {
                    Err("o valor não pode ficar vazio".into())
                } else if input.contains(['\n', '\r']) {
                    Err("o valor não pode ter quebra de linha".into())
                } else {
                    Ok(input.to_string())
                }
            }
            Kind::Chord { .. } => Ok(input.to_string()),
        }
    }

    /// Human text for a plain value: `12 pt`, `ligado`, `Bloco`, `#e8743b`.
    pub fn display(&self, plain: &str) -> String {
        match self.kind {
            Kind::Bool => if plain == "true" {
                "ligado"
            } else {
                "desligado"
            }
            .to_string(),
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
        .map_err(|_| "digite um número inteiro".to_string())?;
    if (min..=max).contains(&n) {
        Ok(n.to_string())
    } else {
        Err(format!("use um valor de {min} a {max}"))
    }
}

fn validate_float(input: &str, min: f64, max: f64) -> Result<String, String> {
    let x: f64 = input
        .replace(',', ".")
        .parse()
        .map_err(|_| "digite um número".to_string())?;
    if !(min..=max).contains(&x) {
        return Err(format!("use um valor de {min} a {max}"));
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
