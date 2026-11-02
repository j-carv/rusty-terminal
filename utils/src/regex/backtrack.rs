//! Backtracking matcher, used only for patterns with back-references (`\(a*\)\1`), which a
//! Thompson NFA cannot express. It explores every path (to find the longest match at a start) and
//! gives up after a step budget, so a hostile pattern cannot hang the program.

use super::parse::{Assertion, Node};
use super::vm::{chars_equal, class_matches, decode, holds};

const STEP_BUDGET: u64 = 5_000_000;

pub struct Backtracker<'a> {
    root: &'a Node,
    icase: bool,
    steps: u64,
    caps: Vec<Option<(usize, usize)>>,
}

type Cont<'k> = &'k mut dyn FnMut(&mut Backtracker, usize) -> bool;

impl<'a> Backtracker<'a> {
    pub fn new(root: &'a Node, icase: bool, groups: usize) -> Backtracker<'a> {
        Backtracker {
            root,
            icase,
            steps: 0,
            caps: vec![None; groups + 1],
        }
    }

    /// Leftmost-longest match at or after `from` (`None` also when the budget ran out).
    pub fn find_at(&mut self, h: &[u8], from: usize) -> Option<(usize, usize)> {
        let root = self.root;
        let mut start = from;
        while start <= h.len() {
            self.steps = 0;
            let mut best: Option<usize> = None;
            self.caps.iter_mut().for_each(|c| *c = None);
            self.m(root, h, start, &mut |_, e| {
                best = Some(best.map_or(e, |b| b.max(e)));
                false
            });
            if let Some(e) = best {
                return Some((start, e));
            }
            if start == h.len() {
                break;
            }
            start += decode(h, start).1;
        }
        None
    }

    /// Capture groups of some match of exactly `start..end` (group 0 is not recorded).
    pub fn captures(
        &mut self,
        h: &[u8],
        start: usize,
        end: usize,
    ) -> Option<Vec<Option<(usize, usize)>>> {
        let root = self.root;
        self.steps = 0;
        self.caps.iter_mut().for_each(|c| *c = None);
        let mut found = None;
        self.m(root, h, start, &mut |s, e| {
            if e == end {
                found = Some(s.caps.clone());
                true
            } else {
                false
            }
        });
        found
    }

    fn m(&mut self, n: &Node, h: &[u8], pos: usize, k: Cont) -> bool {
        self.steps += 1;
        if self.steps > STEP_BUDGET {
            return false;
        }
        match n {
            Node::Empty => k(self, pos),
            Node::Char(c) => {
                if pos < h.len() {
                    let (ch, l) = decode(h, pos);
                    if chars_equal(*c as u32, ch, self.icase) {
                        return k(self, pos + l);
                    }
                }
                false
            }
            Node::Any => {
                if pos < h.len() {
                    let (ch, l) = decode(h, pos);
                    if char::from_u32(ch).is_some() {
                        return k(self, pos + l);
                    }
                }
                false
            }
            Node::Class(cl) => {
                if pos < h.len() {
                    let (ch, l) = decode(h, pos);
                    if class_matches(cl, ch, self.icase) {
                        return k(self, pos + l);
                    }
                }
                false
            }
            Node::Assert(a) => self.assert_then(*a, h, pos, k),
            Node::Seq(v) => self.seq(v, h, pos, k),
            Node::Alt(v) => {
                for a in v {
                    if self.m(a, h, pos, k) {
                        return true;
                    }
                }
                false
            }
            Node::Repeat { node, min, max } => self.rep(node, *min, *max, 0, h, pos, k),
            Node::Group(inner, idx) => {
                let idx = *idx;
                let old = self.caps[idx];
                let r = self.m(inner, h, pos, &mut |s, e| {
                    let prev = s.caps[idx];
                    s.caps[idx] = Some((pos, e));
                    if k(s, e) {
                        true
                    } else {
                        s.caps[idx] = prev;
                        false
                    }
                });
                if !r {
                    self.caps[idx] = old;
                }
                r
            }
            Node::Backref(i) => {
                let Some(Some((a, b))) = self.caps.get(*i).copied() else {
                    return false;
                };
                let (mut x, mut y) = (a, pos);
                while x < b {
                    if y >= h.len() {
                        return false;
                    }
                    let (c1, l1) = decode(h, x);
                    let (c2, l2) = decode(h, y);
                    if !chars_equal(c1, c2, self.icase) {
                        return false;
                    }
                    x += l1;
                    y += l2;
                }
                k(self, y)
            }
        }
    }

    fn assert_then(&mut self, a: Assertion, h: &[u8], pos: usize, k: Cont) -> bool {
        holds(a, h, pos) && k(self, pos)
    }

    fn seq(&mut self, v: &[Node], h: &[u8], pos: usize, k: Cont) -> bool {
        match v.split_first() {
            None => k(self, pos),
            Some((first, rest)) => self.m(first, h, pos, &mut |s, p| s.seq(rest, h, p, k)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rep(
        &mut self,
        node: &Node,
        min: u32,
        max: Option<u32>,
        count: u32,
        h: &[u8],
        pos: usize,
        k: Cont,
    ) -> bool {
        if count < min {
            return self.m(node, h, pos, &mut |s, p| {
                s.rep(node, min, max, count + 1, h, p, k)
            });
        }
        if max.is_none_or(|mx| count < mx)
            && self.m(node, h, pos, &mut |s, p| {
                p != pos && s.rep(node, min, max, count + 1, h, p, k)
            })
        {
            return true;
        }
        k(self, pos)
    }
}
