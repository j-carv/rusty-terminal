//! OSC 133 (shell integration): parses the prompt/command marks and hands them to the grid
//! (`grid/marks.rs` stores them). A sequence that does not parse is ignored.

use crate::core::grid::{Grid, MarkKind};

/// The exit code field of `133;D;<code>[;key=value...]`. Codes are 32-bit; one written as an
/// unsigned number above `i32::MAX` (an NT status such as 3221225477) wraps like the shell's
/// own `$LASTEXITCODE`. Anything else (`aid=...`, empty, overflow) is no code.
pub(crate) fn parse_exit_code(field: &[u8]) -> Option<i32> {
    let text = std::str::from_utf8(field).ok()?;
    let value: i64 = text.parse().ok()?;
    if let Ok(v) = i32::try_from(value) {
        Some(v)
    } else {
        u32::try_from(value).ok().map(|v| v as i32)
    }
}

/// `133;<letter>[;params]`: the mark kind and, for `D`, the exit code.
pub(crate) fn parse_shell_mark(parts: &[&[u8]]) -> Option<(MarkKind, Option<i32>)> {
    let letter = match parts.first()? {
        [b] => *b,
        _ => return None,
    };
    let kind = MarkKind::from_letter(letter)?;
    let exit = match kind {
        MarkKind::CommandEnd => parts.get(1).and_then(|f| parse_exit_code(f)),
        _ => None,
    };
    Some((kind, exit))
}

impl Grid {
    /// OSC 133 (`parts` are the fields after the `133`).
    pub(crate) fn osc_shell_mark(&mut self, parts: &[&[u8]]) {
        if let Some((kind, exit)) = parse_shell_mark(parts) {
            self.add_shell_mark(kind, exit);
        }
    }
}

#[cfg(test)]
mod tests;
