//! Frecency database for the `z` directory jumper (`z.txt`: one `path|rank|last-visit` per line).
//!
//! Scoring follows the classic `z.sh` formula: `rank * 3.75 / ((0.0001 * age + 1) + 0.25)`, so
//! directories used often and recently win. Ranks age (x0.9 and drop below 1) when their sum passes
//! [`MAX_TOTAL_RANK`], which also bounds the file.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Sum of ranks above which every rank is aged.
pub const MAX_TOTAL_RANK: f64 = 9000.0;

/// One remembered directory.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Directory (as the shell reported it).
    pub path: String,
    /// How many times it was visited (aged over time).
    pub rank: f64,
    /// Last visit, seconds since the epoch.
    pub time: u64,
}

/// The parsed database.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Db {
    /// Entries in file order.
    pub entries: Vec<Entry>,
}

fn same_path(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Frecency score of an entry at time `now`.
pub fn score(e: &Entry, now: u64) -> f64 {
    let age = now.saturating_sub(e.time) as f64;
    e.rank * 3.75 / ((0.0001 * age + 1.0) + 0.25)
}

impl Db {
    /// Parses the file text; malformed lines are skipped.
    pub fn parse(text: &str) -> Db {
        let entries = text
            .lines()
            .filter_map(|l| {
                let mut it = l.rsplitn(3, '|');
                let time = it.next()?.trim().parse().ok()?;
                let rank = it.next()?.trim().parse().ok()?;
                let path = it.next()?.to_string();
                (!path.is_empty() && rank > 0.0).then_some(Entry { path, rank, time })
            })
            .collect();
        Db { entries }
    }

    /// Text form of the database.
    pub fn render(&self) -> String {
        self.entries
            .iter()
            .map(|e| format!("{}|{}|{}\n", e.path, e.rank, e.time))
            .collect()
    }

    /// Records a visit to `path` at `now`.
    pub fn add(&mut self, path: &str, now: u64) {
        match self.entries.iter_mut().find(|e| same_path(&e.path, path)) {
            Some(e) => {
                e.rank += 1.0;
                e.time = now;
            }
            None => self.entries.push(Entry {
                path: path.to_string(),
                rank: 1.0,
                time: now,
            }),
        }
        while self.entries.iter().map(|e| e.rank).sum::<f64>() > MAX_TOTAL_RANK {
            for e in &mut self.entries {
                e.rank *= 0.9;
            }
            self.entries.retain(|e| e.rank >= 1.0);
        }
    }

    /// Forgets `path`; true when it was there.
    pub fn remove(&mut self, path: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| !same_path(&e.path, path));
        self.entries.len() != before
    }

    /// Entries matching every fragment in order (case-insensitive, `/` and `\` equivalent), best first.
    /// Matches whose last fragment falls in the final path component come before the others.
    pub fn query(&self, fragments: &[String], now: u64) -> Vec<&Entry> {
        let frags: Vec<String> = fragments
            .iter()
            .map(|f| f.replace('\\', "/").to_lowercase())
            .collect();
        let mut hits: Vec<(&Entry, bool)> = self
            .entries
            .iter()
            .filter_map(|e| {
                let p = e.path.replace('\\', "/").to_lowercase();
                matches_in_order(&p, &frags).then(|| (e, last_in_basename(&p, frags.last())))
            })
            .collect();
        hits.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then(score(b.0, now).total_cmp(&score(a.0, now)))
        });
        hits.into_iter().map(|(e, _)| e).collect()
    }
}

/// All fragments appear in `path` in order, without overlapping.
fn matches_in_order(path: &str, frags: &[String]) -> bool {
    let mut from = 0;
    for f in frags {
        match path[from..].find(f.as_str()) {
            Some(i) => from += i + f.len(),
            None => return false,
        }
    }
    true
}

fn last_in_basename(path: &str, last: Option<&String>) -> bool {
    let base = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    last.is_none_or(|f| base.contains(f.trim_end_matches('/')))
}

/// Location of `z.txt`.
pub fn db_path() -> Option<PathBuf> {
    crate::config::data_dir().map(|d| d.join("z.txt"))
}

/// Loads the database (empty when missing).
pub fn load(path: &Path) -> Db {
    fs::read_to_string(path)
        .map(|t| Db::parse(&t))
        .unwrap_or_default()
}

/// Writes the database through a temporary file so a crash cannot leave half a file.
pub fn save(path: &Path, db: &Db) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let mut f = fs::File::create(&tmp)?;
    f.write_all(db.render().as_bytes())?;
    drop(f);
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

/// Seconds since the epoch.
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_000_000;

    fn db() -> Db {
        let mut d = Db::default();
        for (p, rank, age) in [
            ("/home/u/src/rusty-terminal", 20.0, 100),
            ("/home/u/src/rusty-utils", 5.0, 100),
            ("/home/u/docs/rusty", 8.0, 500_000),
            ("/home/u/src", 3.0, 10),
        ] {
            d.entries.push(Entry {
                path: p.into(),
                rank,
                time: NOW - age,
            });
        }
        d
    }

    fn q(d: &Db, frags: &[&str]) -> Vec<String> {
        let f: Vec<String> = frags.iter().map(|s| s.to_string()).collect();
        d.query(&f, NOW).iter().map(|e| e.path.clone()).collect()
    }

    #[test]
    fn parse_and_render_round_trip() {
        let d = Db::parse("/a/b|3|100\nC:\\x|1.5|7\nbroken\n|1|2\n/z|0|1\n");
        assert_eq!(d.entries.len(), 2);
        assert_eq!(d.entries[1].path, "C:\\x");
        assert_eq!(Db::parse(&d.render()), d);
    }

    #[test]
    fn add_bumps_rank_and_time() {
        let mut d = Db::default();
        d.add("/a", 10);
        d.add("/a", 20);
        d.add("/b", 30);
        assert_eq!(d.entries.len(), 2);
        assert_eq!((d.entries[0].rank, d.entries[0].time), (2.0, 20));
    }

    #[test]
    fn aging_keeps_the_total_bounded() {
        let mut d = Db::default();
        for i in 0..200 {
            d.entries.push(Entry {
                path: format!("/p{i}"),
                rank: 50.0,
                time: 1,
            });
        }
        d.entries.push(Entry {
            path: "/rare".into(),
            rank: 1.0,
            time: 1,
        });
        d.add("/p0", 2);
        assert!(d.entries.iter().all(|e| e.rank >= 1.0));
        assert!(
            d.entries.iter().all(|e| e.path != "/rare"),
            "tiny ranks age out"
        );
        let total: f64 = d.entries.iter().map(|e| e.rank).sum();
        assert!(total < MAX_TOTAL_RANK);
    }

    #[test]
    fn frecency_prefers_frequent_and_recent() {
        let d = db();
        let recent = score(&d.entries[0], NOW);
        let stale = score(&d.entries[2], NOW);
        assert!(recent > stale);
        assert_eq!(q(&d, &["rusty"])[0], "/home/u/src/rusty-terminal");
    }

    #[test]
    fn fragments_must_match_in_order() {
        let d = db();
        assert_eq!(q(&d, &["src", "term"]), ["/home/u/src/rusty-terminal"]);
        assert!(q(&d, &["term", "src"]).is_empty());
        assert_eq!(q(&d, &["docs"]), ["/home/u/docs/rusty"]);
    }

    #[test]
    fn last_fragment_in_the_final_component_wins() {
        let d = db();
        // "src" appears in the middle of the first three paths but only /home/u/src ends with it.
        assert_eq!(q(&d, &["src"])[0], "/home/u/src");
    }

    #[test]
    fn matching_ignores_case_and_slash_style() {
        let mut d = Db::default();
        d.add("C:\\Users\\Joao\\Projects\\Rusty", NOW);
        assert_eq!(q(&d, &["projects/rus"]).len(), 1);
        assert_eq!(q(&d, &["RUSTY"]).len(), 1);
    }

    #[test]
    fn remove_forgets_a_path() {
        let mut d = db();
        assert!(d.remove("/home/u/src"));
        assert!(!d.remove("/home/u/src"));
        assert_eq!(d.entries.len(), 3);
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("rusty-prompt-z-{}", std::process::id()));
        let file = dir.join("nested").join("z.txt");
        let mut d = Db::default();
        d.add("/x", 5);
        save(&file, &d).unwrap();
        assert_eq!(load(&file), d);
        assert_eq!(load(&dir.join("missing.txt")), Db::default());
        let _ = fs::remove_dir_all(&dir);
    }
}
