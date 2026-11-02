//! Ahead/behind counting: `git rev-list --left-right --count head...upstream` with a commit cap.

use super::odb::{parse_commit, Commit, Kind, Odb};
use super::Oid;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};

const FROM_HEAD: u8 = 1;
const FROM_UPSTREAM: u8 = 2;
const BOTH: u8 = FROM_HEAD | FROM_UPSTREAM;

/// Commits read so far (`None` = unreadable, e.g. beyond a shallow boundary).
struct Commits<'a> {
    odb: &'a Odb,
    cache: HashMap<Oid, Option<Commit>>,
}

impl Commits<'_> {
    fn get(&mut self, oid: &Oid) -> Option<&Commit> {
        let odb = self.odb;
        self.cache
            .entry(*oid)
            .or_insert_with(|| {
                let obj = odb.read(oid)?;
                (obj.kind == Kind::Commit)
                    .then(|| parse_commit(&obj.data))
                    .flatten()
            })
            .as_ref()
    }
}

/// Extra pops after every queued commit is reachable from both sides, to absorb commit-date skew.
const SLOP: usize = 8;

/// Whether the walk may stop: every queued commit is reachable from both sides and every commit that is
/// still reachable from one side only is newer than all of them (so it cannot be one of their ancestors).
fn can_stop(
    commits: &mut Commits,
    flags: &HashMap<Oid, u8>,
    queue: &BinaryHeap<(i64, Reverse<u64>, Oid)>,
) -> bool {
    if !queue.iter().all(|(_, _, o)| flags[o] == BOTH) {
        return false;
    }
    let newest_queued = queue.peek().map_or(i64::MIN, |e| e.0);
    flags
        .iter()
        .filter(|(_, &f)| f != BOTH)
        .all(|(o, _)| commits.get(o).is_none_or(|c| c.time > newest_queued))
}

/// Counts `(ahead, behind)` of `head` relative to `upstream`.
///
/// Both tips paint their ancestors with a side flag, newest commit first (ties keep discovery order). A
/// commit whose flags grow is queued again, so the final flags do not depend on the visiting order; the
/// order only decides when the walk can stop (see [`can_stop`]). Returns `None` when the walk needs more
/// than `cap` commits (the caller shows "many") or the starting commits cannot be read. Clock skew larger
/// than the slop can still miscount, like git's own walk.
pub fn ahead_behind(odb: &Odb, head: &Oid, upstream: &Oid, cap: usize) -> Option<(u32, u32)> {
    if head == upstream {
        return Some((0, 0));
    }
    let mut commits = Commits {
        odb,
        cache: HashMap::new(),
    };
    let mut flags: HashMap<Oid, u8> = HashMap::new();
    let mut propagated: HashMap<Oid, u8> = HashMap::new();
    let mut queue: BinaryHeap<(i64, Reverse<u64>, Oid)> = BinaryHeap::new();
    let mut seq = 0u64;
    for (oid, flag) in [(head, FROM_HEAD), (upstream, FROM_UPSTREAM)] {
        let time = commits.get(oid)?.time;
        *flags.entry(*oid).or_insert(0) |= flag;
        queue.push((time, Reverse(seq), *oid));
        seq += 1;
    }
    let mut pops = 0usize;
    let mut slop = SLOP;
    while let Some((_, _, oid)) = queue.pop() {
        let flag = flags[&oid];
        if propagated.insert(oid, flag) == Some(flag) {
            continue;
        }
        pops += 1;
        if pops > cap {
            return None;
        }
        // A root or a shallow boundary has no readable parents; that is fine.
        let parents = commits
            .get(&oid)
            .map(|c| c.parents.clone())
            .unwrap_or_default();
        for parent in parents {
            let slot = flags.entry(parent).or_insert(0);
            if *slot | flag == *slot {
                continue;
            }
            *slot |= flag;
            if let Some(c) = commits.get(&parent) {
                queue.push((c.time, Reverse(seq), parent));
                seq += 1;
            }
        }
        if can_stop(&mut commits, &flags, &queue) {
            if slop == 0 {
                break;
            }
            slop -= 1;
        } else {
            slop = SLOP;
        }
    }
    let count = |side: u8| flags.values().filter(|&&f| f == side).count() as u32;
    Some((count(FROM_HEAD), count(FROM_UPSTREAM)))
}
