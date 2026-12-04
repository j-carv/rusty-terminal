//! Command suggestions: the commands already used that look like what is being typed.
//!
//! [`History`] keeps the commands, oldest first and each one once (using a command again
//! moves it to the end). It is filled from the history file of the shell's line editor
//! ([`History::load`], one command per line) and with every command run in a pane
//! ([`History::push`]). [`History::matches`] answers the list shown under the command line:
//! first the commands that start with the typed text, then the ones that contain it, the most
//! recent first in each group. [`rest`] is the part of a suggestion still to be typed, shown
//! dimmed after the cursor, and [`place`] says which cells the list takes.

/// Most suggestions listed at once.
pub const MAX_SHOWN: usize = 10;
/// Most commands remembered (the oldest go first).
pub const MAX_HISTORY: usize = 4096;
/// Longest command remembered, in bytes.
const MAX_COMMAND: usize = 512;

#[derive(Debug, Default)]
pub struct History {
    items: Vec<String>,
}

impl History {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Remembers `command` as the most recent one. Blank, multi-line and huge ones are not
    /// kept.
    pub fn push(&mut self, command: &str) {
        let command = command.trim();
        if command.is_empty() || command.len() > MAX_COMMAND || command.contains(['\n', '\r']) {
            return;
        }
        self.items.retain(|old| old != command);
        self.items.push(command.to_string());
        if self.items.len() > MAX_HISTORY {
            let extra = self.items.len() - MAX_HISTORY;
            self.items.drain(..extra);
        }
    }

    /// Adds the commands of a history file: one per line, oldest first. A line ending in a
    /// backtick continues on the next one (a multi-line command): none of its lines is kept.
    pub fn load(&mut self, text: &str) {
        let mut continued = false;
        for line in text.lines() {
            let continues = line.ends_with('`');
            if !continued && !continues {
                self.push(line);
            }
            continued = continues;
        }
    }

    /// Up to [`MAX_SHOWN`] commands for `typed`: the ones that start with it, then the ones
    /// that contain it, most recent first; the case of ASCII letters does not matter. Nothing for blank
    /// text, and the command exactly as typed is left out.
    pub fn matches(&self, typed: &str) -> Vec<&str> {
        let want = typed.trim_start().to_ascii_lowercase();
        let mut found = Vec::new();
        if want.is_empty() {
            return found;
        }
        let lowered: Vec<String> = self.items.iter().map(|c| c.to_ascii_lowercase()).collect();
        for starts in [true, false] {
            for (item, low) in self.items.iter().zip(&lowered).rev() {
                if found.len() == MAX_SHOWN {
                    return found;
                }
                let hit = match starts {
                    true => low.starts_with(&want),
                    false => !low.starts_with(&want) && low.contains(&want),
                };
                if hit && *low != want {
                    found.push(item.as_str());
                }
            }
        }
        found
    }
}

/// What is left of `suggestion` after `typed`, when it starts with it (ASCII case aside).
pub fn rest<'a>(typed: &str, suggestion: &'a str) -> Option<&'a str> {
    let typed = typed.trim_start();
    let head = suggestion.get(..typed.len())?;
    (!typed.is_empty() && head.eq_ignore_ascii_case(typed)).then(|| &suggestion[typed.len()..])
}

/// The cells of the list: `height` rows of `width` cells from row `top` and column `left`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    pub top: usize,
    pub left: usize,
    pub width: usize,
    pub height: usize,
}

/// Narrowest and widest list, in cells (a cell of margin on each side included).
const MIN_WIDTH: usize = 16;
const MAX_WIDTH: usize = 72;

/// Where the list of `items` goes in a grid of `(cols, rows)` cells when the command line
/// starts at column `start` of row `row`: under that row, or over it when everything fits
/// only there; with room for neither, on the side with more rows, showing the first ones.
/// `None` when no row is free.
pub fn place(
    items: &[String],
    start: usize,
    row: usize,
    (cols, rows): (usize, usize),
) -> Option<Place> {
    let (above, below) = (row.min(rows), rows.saturating_sub(row + 1));
    let wanted = items.len().min(MAX_SHOWN);
    let under = below >= wanted || below >= above;
    let height = wanted.min(if under { below } else { above });
    if height == 0 {
        return None;
    }
    let longest = items[..height].iter().map(|i| i.chars().count()).max()?;
    let width = (longest + 2).clamp(MIN_WIDTH, MAX_WIDTH).min(cols);
    Some(Place {
        top: if under { row + 1 } else { row - height },
        left: start.min(cols - width),
        width,
        height,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("command number {i}")).collect()
    }

    #[test]
    fn the_list_goes_under_the_line_or_over_it_when_only_there_it_fits() {
        let three = items(3);
        let under = place(&three, 2, 4, (80, 24)).unwrap();
        assert_eq!((under.top, under.left, under.height), (5, 2, 3));
        assert_eq!(under.width, "command number 0".len() + 2);
        // The last rows of the screen: over the line.
        let over = place(&three, 2, 22, (80, 24)).unwrap();
        assert_eq!((over.top, over.height), (19, 3));
        // Room for neither: the side with more rows, showing the first ones.
        let cut = place(&items(10), 0, 3, (80, 8)).unwrap();
        assert_eq!((cut.top, cut.height), (4, 4));
        assert_eq!(place(&three, 0, 0, (80, 1)), None);
    }

    #[test]
    fn the_list_stays_inside_the_grid_and_between_its_narrowest_and_widest() {
        let short = vec!["ls".to_string()];
        let p = place(&short, 70, 0, (80, 24)).unwrap();
        assert_eq!((p.left, p.width), (64, 16), "pushed left to fit");
        let long = vec!["x".repeat(200)];
        assert_eq!(place(&long, 5, 0, (100, 24)).unwrap().width, 72);
        let narrow = place(&long, 5, 0, (10, 24)).unwrap();
        assert_eq!((narrow.left, narrow.width), (0, 10));
    }

    fn history(commands: &[&str]) -> History {
        let mut h = History::default();
        commands.iter().for_each(|c| h.push(c));
        h
    }

    #[test]
    fn commands_that_start_with_the_text_come_first_then_the_ones_that_contain_it() {
        let h = history(&[
            "git status",
            "cargo test",
            "echo git",
            "git push",
            "Git log",
        ]);
        assert_eq!(
            h.matches("git"),
            ["Git log", "git push", "git status", "echo git"]
        );
        assert_eq!(h.matches("GIT P"), ["git push"]);
        assert_eq!(h.matches("test"), ["cargo test"]);
    }

    #[test]
    fn nothing_for_blank_text_and_the_typed_command_itself_is_left_out() {
        let h = history(&["git status", "git status -sb"]);
        assert!(h.matches("").is_empty());
        assert!(h.matches("   ").is_empty());
        assert_eq!(h.matches("git status"), ["git status -sb"]);
        assert!(h.matches("zzz").is_empty());
    }

    #[test]
    fn a_command_used_again_moves_to_the_end_and_is_kept_once() {
        let h = history(&["ls", "cd src", "  ls  ", "", "a\nb"]);
        assert_eq!(h.len(), 2);
        assert_eq!(h.matches("l"), ["ls"]);
        assert_eq!(
            history(&["ls", "cd src", "ls"]).matches("s"),
            ["ls", "cd src"]
        );
    }

    #[test]
    fn at_most_ten_are_listed_and_the_oldest_commands_are_forgotten() {
        let mut h = History::default();
        for i in 0..MAX_HISTORY + 5 {
            h.push(&format!("run {i}"));
        }
        assert_eq!(h.len(), MAX_HISTORY);
        let found = h.matches("run");
        assert_eq!(found.len(), MAX_SHOWN);
        assert_eq!(found[0], format!("run {}", MAX_HISTORY + 4));
        assert!(h.matches("run 4 ").is_empty(), "run 4 was dropped");
        h.push(&"x".repeat(MAX_COMMAND + 1));
        assert_eq!(h.len(), MAX_HISTORY);
    }

    #[test]
    fn a_history_file_is_one_command_per_line_without_the_multi_line_ones() {
        let mut h = History::default();
        h.load("git status\r\nforeach ($x in 1..3) {`\n  $x`\n}\ncargo build\n\n");
        assert_eq!(h.len(), 2);
        assert_eq!(h.matches("c"), ["cargo build"]);
        assert_eq!(h.matches("gi"), ["git status"]);
    }

    #[test]
    fn the_rest_of_a_suggestion_is_what_follows_the_typed_text() {
        assert_eq!(rest("git", "git status"), Some(" status"));
        assert_eq!(rest("GIT s", "git status"), Some("tatus"));
        assert_eq!(rest("git status", "git status"), Some(""));
        assert_eq!(rest("status", "git status"), None);
        assert_eq!(rest("", "git status"), None);
        // Never cuts a character in half.
        assert_eq!(rest("a", "ção"), None);
        assert_eq!(rest("çã", "ção"), Some("o"));
    }
}
