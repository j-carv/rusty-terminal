//! What the installer does and shows, with no drawing and no system calls: the choices on
//! its one screen, the `msiexec` command they turn into, where each control sits, and the
//! words in Portuguese and in English.
//!
//! The installer carries the Rusty `.msi` and runs it quietly (see `docs/INSTALL.md` for
//! the features and properties named here).

/// Size of the window in pixels at 96 DPI.
pub const WIDTH: i32 = 720;
pub const HEIGHT: i32 = 500;

/// The choices on the first screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    pub start_menu: bool,
    pub desktop: bool,
    pub context_menu: bool,
    pub path: bool,
}

impl Default for Options {
    /// What the `.msi` installs when nothing is asked: all but the desktop shortcut.
    fn default() -> Self {
        Options {
            start_menu: true,
            desktop: false,
            context_menu: true,
            path: true,
        }
    }
}

/// How many choices there are, and their order on the screen.
pub const CHOICES: usize = 4;

impl Options {
    pub fn get(&self, index: usize) -> bool {
        [self.start_menu, self.desktop, self.context_menu, self.path][index]
    }

    pub fn toggle(&mut self, index: usize) {
        match index {
            0 => self.start_menu = !self.start_menu,
            1 => self.desktop = !self.desktop,
            2 => self.context_menu = !self.context_menu,
            _ => self.path = !self.path,
        }
    }
}

/// The arguments of `msiexec` for a quiet install of `msi` with these choices.
///
/// With the PATH wanted, the package's own defaults apply and only what was turned off is
/// removed (`ADDLOCAL=ALL` first when the desktop shortcut, off by default, is wanted).
/// Without it, the features are listed one by one, since naming the PATH feature would fail
/// on a package built without it and `ADDLOCAL=ALL` would bring it back.
pub fn msi_args(msi: &str, o: &Options) -> Vec<String> {
    let mut args = vec![
        "/i".to_string(),
        msi.to_string(),
        "/qn".into(),
        "/norestart".into(),
    ];
    let optional = [
        ("StartMenu", o.start_menu),
        ("DesktopShortcut", o.desktop),
        ("ContextMenu", o.context_menu),
    ];
    if o.path {
        if o.desktop {
            args.push("ADDLOCAL=ALL".into());
        }
        let off: Vec<&str> = optional
            .iter()
            .filter(|(name, on)| !on && *name != "DesktopShortcut")
            .map(|(name, _)| *name)
            .collect();
        if !off.is_empty() {
            args.push(format!("REMOVE={}", off.join(",")));
        }
    } else {
        let mut on = vec!["Main", "SettingsTool", "Prompt", "Utils"];
        on.extend(optional.iter().filter(|(_, on)| *on).map(|(name, _)| *name));
        args.push(format!("ADDLOCAL={}", on.join(",")));
        args.push("ADDTOPATH=0".into());
    }
    args
}

/// Where the installer is in its one job.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// Showing the choices.
    Ready,
    /// `msiexec` is running.
    Installing,
    Done,
    /// `msiexec` ended with this code (or could not start: `u32::MAX`).
    Failed(u32),
}

/// What `msiexec` said. 0 is success; 3010 is success that wants a restart.
pub fn stage_after(exit_code: u32) -> Stage {
    match exit_code {
        0 | 3010 => Stage::Done,
        code => Stage::Failed(code),
    }
}

/// Something on the screen that can be clicked or reached with Tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Close,
    Choice(usize),
    /// The big button: install, or open Rusty once installed.
    Primary,
    /// The quiet button beside it, on the last screen: close.
    Secondary,
}

/// A rectangle in pixels at 96 DPI: left, top, width, height.
pub type Area = (i32, i32, i32, i32);

/// The controls of `stage` and where each one is, in Tab order.
pub fn controls(stage: Stage) -> Vec<(Control, Area)> {
    let close = (Control::Close, (WIDTH - 48, 8, 40, 32));
    match stage {
        Stage::Ready => {
            let mut list: Vec<(Control, Area)> = (0..CHOICES)
                .map(|i| {
                    let (col, row) = ((i % 2) as i32, (i / 2) as i32);
                    (
                        Control::Choice(i),
                        (112 + col * 256, 250 + row * 44, 240, 36),
                    )
                })
                .collect();
            list.push((Control::Primary, (220, 358, 280, 52)));
            list.push(close);
            list
        }
        Stage::Installing => Vec::new(),
        Stage::Done => vec![
            (Control::Primary, (176, 340, 220, 52)),
            (Control::Secondary, (408, 340, 136, 52)),
            close,
        ],
        Stage::Failed(_) => vec![(Control::Secondary, (292, 340, 136, 52)), close],
    }
}

/// The control at point `(x, y)` of a window drawn at `dpi`.
pub fn control_at(stage: Stage, (x, y): (i32, i32), dpi: u32) -> Option<Control> {
    let to_96 = |v: i32| v * 96 / dpi.max(1) as i32;
    let (x, y) = (to_96(x), to_96(y));
    controls(stage)
        .into_iter()
        .find(|&(_, (l, t, w, h))| x >= l && x < l + w && y >= t && y < t + h)
        .map(|(control, _)| control)
}

/// The control Tab moves to from `current` (`back` for Shift+Tab).
pub fn next_focus(stage: Stage, current: Option<Control>, back: bool) -> Option<Control> {
    let list: Vec<Control> = controls(stage).into_iter().map(|(c, _)| c).collect();
    if list.is_empty() {
        return None;
    }
    let step = if back { list.len() - 1 } else { 1 };
    let index = match current.and_then(|c| list.iter().position(|&x| x == c)) {
        Some(i) => (i + step) % list.len(),
        None if back => list.len() - 1,
        None => 0,
    };
    Some(list[index])
}

/// The words on the screen.
pub struct Words {
    pub tagline: &'static str,
    pub choices: [&'static str; CHOICES],
    pub install: &'static str,
    pub place: &'static str,
    pub installing: &'static str,
    pub wait: &'static str,
    pub done: &'static str,
    pub done_hint: &'static str,
    pub open: &'static str,
    pub close: &'static str,
    pub failed: &'static str,
    pub failed_hint: &'static str,
    pub no_package: &'static str,
}

pub const PORTUGUESE: Words = Words {
    tagline: "O terminal para Windows que cabe em 1 MB.",
    choices: [
        "Atalho no Menu Iniciar",
        "Atalho na Área de Trabalho",
        "\"Open in Rusty\" no Explorer",
        "Adicionar ao PATH",
    ],
    install: "Instalar",
    place: "Só para você, sem pedir administrador. Desinstala em Aplicativos.",
    installing: "Instalando…",
    wait: "Leva poucos segundos.",
    done: "Rusty instalado.",
    done_hint: "Ctrl+Shift+P abre a lista de tudo o que ele faz.",
    open: "Abrir o Rusty",
    close: "Fechar",
    failed: "Não foi possível instalar.",
    failed_hint: "O instalador do Windows terminou com o código",
    no_package: "Este instalador foi montado sem o pacote do Rusty.",
};

pub const ENGLISH: Words = Words {
    tagline: "The terminal for Windows that fits in 1 MB.",
    choices: [
        "Start Menu shortcut",
        "Desktop shortcut",
        "\"Open in Rusty\" in Explorer",
        "Add to PATH",
    ],
    install: "Install",
    place: "Just for you, no administrator needed. Uninstall from Apps.",
    installing: "Installing…",
    wait: "It takes a few seconds.",
    done: "Rusty is installed.",
    done_hint: "Ctrl+Shift+P lists everything it can do.",
    open: "Open Rusty",
    close: "Close",
    failed: "Could not install.",
    failed_hint: "The system installer ended with code",
    no_package: "This installer was built without the Rusty package.",
};

/// The words for a system language id (`GetUserDefaultUILanguage`): Portuguese for any
/// Portuguese, English otherwise.
pub fn words_for(language_id: u16) -> &'static Words {
    const LANG_PORTUGUESE: u16 = 0x16;
    if language_id & 0x3FF == LANG_PORTUGUESE {
        &PORTUGUESE
    } else {
        &ENGLISH
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(o: Options) -> String {
        msi_args("C:\\t\\rusty.msi", &o)[2..].join(" ")
    }

    #[test]
    fn the_default_choices_ask_the_package_for_nothing_special() {
        assert_eq!(args(Options::default()), "/qn /norestart");
        let all = msi_args("x.msi", &Options::default());
        assert_eq!(&all[..2], ["/i", "x.msi"]);
    }

    #[test]
    fn the_desktop_shortcut_needs_everything_and_removals_come_after() {
        let o = Options {
            desktop: true,
            ..Options::default()
        };
        assert_eq!(args(o), "/qn /norestart ADDLOCAL=ALL");
        let o = Options {
            desktop: true,
            start_menu: false,
            context_menu: false,
            path: true,
        };
        assert_eq!(
            args(o),
            "/qn /norestart ADDLOCAL=ALL REMOVE=StartMenu,ContextMenu"
        );
        let o = Options {
            context_menu: false,
            ..Options::default()
        };
        assert_eq!(args(o), "/qn /norestart REMOVE=ContextMenu");
    }

    #[test]
    fn without_the_path_the_features_are_listed_and_the_path_one_is_never_named() {
        let o = Options {
            path: false,
            ..Options::default()
        };
        assert_eq!(
            args(o),
            "/qn /norestart ADDLOCAL=Main,SettingsTool,Prompt,Utils,StartMenu,ContextMenu ADDTOPATH=0"
        );
        let o = Options {
            path: false,
            desktop: true,
            start_menu: false,
            context_menu: false,
        };
        assert_eq!(
            args(o),
            "/qn /norestart ADDLOCAL=Main,SettingsTool,Prompt,Utils,DesktopShortcut ADDTOPATH=0"
        );
        for bits in 0..16u8 {
            let o = Options {
                start_menu: bits & 1 != 0,
                desktop: bits & 2 != 0,
                context_menu: bits & 4 != 0,
                path: bits & 8 != 0,
            };
            assert!(!args(o).contains("PathEnv"), "{o:?}");
        }
    }

    #[test]
    fn toggling_a_choice_flips_only_that_one() {
        let mut o = Options::default();
        for i in 0..CHOICES {
            let before = o;
            o.toggle(i);
            assert_ne!(o.get(i), before.get(i));
            assert_eq!(
                (0..CHOICES).filter(|&j| o.get(j) != before.get(j)).count(),
                1
            );
        }
    }

    #[test]
    fn msiexec_codes_become_done_or_failed() {
        assert_eq!(stage_after(0), Stage::Done);
        assert_eq!(stage_after(3010), Stage::Done);
        assert_eq!(stage_after(1603), Stage::Failed(1603));
    }

    #[test]
    fn controls_fit_the_window_and_do_not_overlap() {
        for stage in [
            Stage::Ready,
            Stage::Installing,
            Stage::Done,
            Stage::Failed(1),
        ] {
            let list = controls(stage);
            for (i, &(_, (l, t, w, h))) in list.iter().enumerate() {
                assert!(
                    l >= 0 && t >= 0 && l + w <= WIDTH && t + h <= HEIGHT,
                    "{stage:?}"
                );
                for &(_, (l2, t2, w2, h2)) in &list[i + 1..] {
                    let apart = l + w <= l2 || l2 + w2 <= l || t + h <= t2 || t2 + h2 <= t;
                    assert!(apart, "{stage:?}: two controls overlap");
                }
            }
        }
    }

    #[test]
    fn a_click_finds_its_control_at_any_dpi() {
        assert_eq!(
            control_at(Stage::Ready, (360, 380), 96),
            Some(Control::Primary)
        );
        assert_eq!(
            control_at(Stage::Ready, (720, 760), 192),
            Some(Control::Primary)
        );
        assert_eq!(
            control_at(Stage::Ready, (120, 260), 96),
            Some(Control::Choice(0))
        );
        assert_eq!(
            control_at(Stage::Ready, (380, 300), 96),
            Some(Control::Choice(3))
        );
        assert_eq!(
            control_at(Stage::Ready, (700, 20), 96),
            Some(Control::Close)
        );
        assert_eq!(control_at(Stage::Ready, (20, 20), 96), None);
        assert_eq!(control_at(Stage::Installing, (360, 380), 96), None);
    }

    #[test]
    fn tab_walks_the_controls_and_wraps_both_ways() {
        let first = next_focus(Stage::Ready, None, false);
        assert_eq!(first, Some(Control::Choice(0)));
        assert_eq!(next_focus(Stage::Ready, first, true), Some(Control::Close));
        assert_eq!(next_focus(Stage::Ready, Some(Control::Close), false), first);
        assert_eq!(
            next_focus(Stage::Ready, Some(Control::Choice(3)), false),
            Some(Control::Primary)
        );
        assert_eq!(next_focus(Stage::Installing, None, false), None);
        assert_eq!(
            next_focus(Stage::Done, Some(Control::Choice(1)), false),
            Some(Control::Primary)
        );
    }

    #[test]
    fn the_language_follows_the_system() {
        assert_eq!(words_for(0x0416).install, "Instalar"); // pt-BR
        assert_eq!(words_for(0x0816).install, "Instalar"); // pt-PT
        assert_eq!(words_for(0x0409).install, "Install"); // en-US
    }
}
