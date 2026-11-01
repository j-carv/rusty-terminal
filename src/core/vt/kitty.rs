//! Kitty keyboard protocol flags: the current set and the stack that `CSI > u` pushes
//! and `CSI < u` pops (<https://sw.kovidgoyal.net/kitty/keyboard-protocol/>).
//! The grid keeps one [`KittyFlags`] per screen, so the alternate screen starts clean.

#[cfg(test)]
mod tests;

/// Deepest stack kept. A push onto a full stack drops the oldest entry (as kitty does), so
/// a program that keeps pushing cannot make the terminal grow.
pub const MAX_DEPTH: usize = 16;
/// The protocol defines five flag bits (0..=31); other bits are masked out.
const FLAG_MASK: u16 = 0x1F;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct KittyFlags {
    current: u8,
    /// Flags saved by pushes, oldest first.
    stack: Vec<u8>,
}

impl KittyFlags {
    pub(crate) fn current(&self) -> u8 {
        self.current
    }

    pub(crate) fn depth(&self) -> usize {
        self.stack.len()
    }

    /// `CSI = flags ; mode u`: mode 1 replaces the flags, 2 sets the given bits and 3 clears
    /// them. Any other mode changes nothing.
    pub(crate) fn set(&mut self, flags: u16, mode: usize) {
        let bits = mask(flags);
        match mode {
            1 => self.current = bits,
            2 => self.current |= bits,
            3 => self.current &= !bits,
            _ => {}
        }
    }

    /// `CSI > flags u`: saves the current flags and makes `flags` current.
    pub(crate) fn push(&mut self, flags: u16) {
        if self.stack.len() == MAX_DEPTH {
            self.stack.remove(0);
        }
        self.stack.push(self.current);
        self.current = mask(flags);
    }

    /// `CSI < n u`: pops `n` entries. Popping more than the stack holds empties it and
    /// resets the flags to 0.
    pub(crate) fn pop(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        if n > self.stack.len() {
            self.stack.clear();
            self.current = 0;
        } else {
            let keep = self.stack.len() - n;
            self.current = self.stack[keep];
            self.stack.truncate(keep);
        }
    }
}

fn mask(flags: u16) -> u8 {
    (flags & FLAG_MASK) as u8
}
