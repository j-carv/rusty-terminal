//! `rusty-prompt preview`: a theme drawn over a short, realistic terminal session (prompts, the commands
//! typed after them and a little output). Used for screenshots and for choosing a theme without touching
//! a repository.

use crate::ansi::{ColorMode, Out, Rgb, Shell, Style};
use crate::facts::{Facts, Marker};
use crate::git::{Counts, GitStatus, HeadInfo, State};
use crate::render::{render, RenderOpts};
use crate::sys::TimeOfDay;
use crate::theme::Theme;

/// One prompt of the fake session with what the user typed and what came back.
pub struct Step {
    /// State shown by the prompt (it reports the previous command).
    pub facts: Facts,
    /// The command typed after the prompt (empty for the final, idle prompt).
    pub command: &'static str,
    /// Output lines of the command.
    pub output: &'static [&'static str],
}

fn counts(staged: u32, modified: u32, deleted: u32, untracked: u32, conflicted: u32) -> Counts {
    Counts {
        staged: Some(staged),
        modified: Some(modified),
        deleted: Some(deleted),
        untracked: Some(untracked),
        conflicted: Some(conflicted),
    }
}

fn repo(
    branch: &str,
    ahead_behind: (u32, u32),
    counts: Counts,
    stash: u32,
    state: Option<State>,
) -> GitStatus {
    GitStatus {
        head: HeadInfo::Branch(branch.to_string()),
        oid: Some([0x5a; 20]),
        upstream: Some(format!("origin/{branch}")),
        upstream_gone: false,
        ahead_behind: Some(ahead_behind),
        ahead_behind_capped: false,
        state,
        stash,
        counts,
    }
}

fn base(cwd: &str, width: usize, minute: u8) -> Facts {
    Facts {
        cwd: cwd.to_string(),
        home: Some("/home/demo".to_string()),
        width,
        time: Some(TimeOfDay {
            hour: 14,
            minute,
            second: 7,
        }),
        user: Some("demo".to_string()),
        host: Some("box".to_string()),
        ..Facts::default()
    }
}

fn feature_branch(f: &mut Facts) {
    f.git = Some(repo("feat/themes", (2, 0), counts(3, 2, 1, 4, 0), 2, None));
}

/// The session shown for every theme, laid out for a terminal `width` columns wide.
pub fn session(width: usize) -> Vec<Step> {
    let src = "/home/demo/src/rusty-terminal/prompt/src";
    let mut clean = base("/home/demo/src/rusty-terminal", width, 21);
    clean.git = Some(repo("main", (0, 0), counts(0, 0, 0, 0, 0), 0, None));

    let mut dirty = base(src, width, 24);
    feature_branch(&mut dirty);

    let mut slow = base(src, width, 25);
    feature_branch(&mut slow);
    slow.duration_ms = Some(14_200);

    let mut failed = base(src, width, 25);
    feature_branch(&mut failed);
    failed.status = 101;

    let mut merge = base("/home/demo/src/rusty-terminal", width, 31);
    merge.git = Some(repo(
        "feat/themes",
        (2, 0),
        counts(1, 0, 0, 0, 2),
        2,
        Some(State {
            kind: "merge",
            step: None,
        }),
    ));
    merge.status = 1;

    let mut env = base("/home/demo/work/api", width, 38);
    env.git = Some(repo("main", (0, 0), counts(0, 1, 0, 0, 0), 0, None));
    env.venv = Some("api".to_string());
    env.node = Some(Marker {
        hint: Some("20".to_string()),
    });
    env.rust = Some(Marker::default());
    env.ssh = true;
    env.jobs = 1;

    let mut web = base("/home/demo/projects/webshop/src/components", width, 44);
    web.git = Some(repo(
        "feature/dark-mode",
        (0, 3),
        counts(0, 1, 0, 0, 0),
        0,
        None,
    ));

    let mut idle = base("C:/Windows/System32", width, 52);
    idle.admin = true;

    let step = |facts, command, output| Step {
        facts,
        command,
        output,
    };
    vec![
        step(clean, "git status -sb", &["## main...origin/main"]),
        step(
            dirty,
            "cargo build --release",
            &["    Finished `release` profile [optimized] target(s) in 14.2s"],
        ),
        step(slow, "cargo tset", &["error: no such command: `tset`"]),
        step(
            failed,
            "git merge main",
            &[
                "Auto-merging src/auth.rs",
                "CONFLICT (content): Merge conflict in src/auth.rs",
                "Automatic merge failed; fix conflicts and then commit the result.",
            ],
        ),
        step(merge, "cd ~/work/api", &[]),
        step(
            env,
            "python manage.py migrate",
            &["No migrations to apply."],
        ),
        step(web, "ls", &["Button.tsx  Footer.tsx  Header.tsx"]),
        step(idle, "", &[]),
    ]
}

/// Renders `theme` over the session: each prompt, the command typed after it and its output.
pub fn render_session(theme: &Theme, width: usize, color: ColorMode) -> String {
    let command_style = Style::fg(Rgb(0x7B, 0xC9, 0x6F));
    let mut text = String::new();
    for (i, step) in session(width).iter().enumerate() {
        let opts = RenderOpts {
            shell: Shell::Plain,
            color,
            first: i == 0,
        };
        text.push_str(&render(theme, &step.facts, &opts));
        if step.command.is_empty() {
            return text;
        }
        let (word, rest) = step.command.split_once(' ').unwrap_or((step.command, ""));
        let mut typed = Out::new(color);
        typed.styled(command_style, word);
        typed.styled(Style::default(), &format!(" {rest}"));
        text.push_str(&typed.finish(Shell::Plain));
        text.push('\n');
        for line in step.output {
            text.push_str(line);
            text.push('\n');
        }
    }
    text
}

/// Renders every theme one after the other, each introduced by a small muted label.
pub fn render_all(themes: &[Theme], width: usize, color: ColorMode) -> String {
    let muted = Style::fg(Rgb(0x8B, 0x93, 0xA1));
    let mut text = String::new();
    for theme in themes {
        let mut label = Out::new(color);
        label.styled(muted, &format!("\u{2500}\u{2500} {}", theme.name));
        text.push_str(&label.finish(Shell::Plain));
        text.push_str("\n\n");
        text.push_str(&render_session(theme, width, color));
        text.push_str("\n\n");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::BUILTIN;
    use crate::width::{strip_ansi, visible_width};

    fn themes() -> Vec<Theme> {
        BUILTIN
            .iter()
            .map(|(n, _)| Theme::load_builtin(n, None).unwrap().unwrap())
            .collect()
    }

    #[test]
    fn session_looks_like_a_terminal_not_a_catalogue() {
        let t = &themes()[0];
        let out = strip_ansi(&render_session(t, 100, ColorMode::TrueColor));
        for needle in [
            "git status -sb",
            "cargo tset",
            "No migrations to apply.",
            "CONFLICT",
        ] {
            assert!(out.contains(needle), "{needle}");
        }
        assert!(
            out.trim_end().ends_with('\u{276f}'),
            "ends on an idle prompt"
        );
    }

    #[test]
    fn every_theme_shows_every_command() {
        let out = strip_ansi(&render_all(&themes(), 100, ColorMode::None));
        for (name, _) in BUILTIN {
            assert!(out.contains(&format!("\u{2500}\u{2500} {name}")));
        }
        for step in session(100).iter().filter(|s| !s.command.is_empty()) {
            assert_eq!(
                out.matches(step.command).count(),
                BUILTIN.len(),
                "{}",
                step.command
            );
        }
        assert!(!out.contains('\u{1b}'));
    }

    #[test]
    fn lines_fit_the_requested_width() {
        for width in [80usize, 100, 140] {
            for line in render_all(&themes(), width, ColorMode::TrueColor).lines() {
                assert!(
                    visible_width(line) < width,
                    "width {width}: {line:?} is {} cells",
                    visible_width(line)
                );
            }
        }
    }
}
