//! A minimal `git status`: branch, upstream distance, in-progress operation, stash and file counts.
//!
//! The file counts are computed in three phases, each bounded by a shared deadline: staged changes
//! (index vs HEAD tree, skipping subtrees the cache-tree proves identical), unstaged changes (index vs
//! working tree, stat first and content hash only when stat disagrees or is racy) and untracked files
//! (a walk that honours `.gitignore`). A phase that runs out of time reports `None` ("?").

use super::config::Config;
use super::ignore::{base_layers, is_ignored, IgnoreFile, Layers};
use super::index::{CacheTree, Child, Entry, Index, IndexError};
use super::odb::{parse_commit, parse_tree, Kind, Odb, TreeEntry};
use super::refs::{read_head, resolve, stash_count, Head};
use super::revwalk::ahead_behind;
use super::sha1::Sha1;
use super::{Oid, Repo};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering as AtomicOrdering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// What HEAD is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeadInfo {
    /// On a branch that has commits.
    Branch(String),
    /// Detached at a commit.
    Detached(Oid),
    /// On a branch that has no commits yet.
    Unborn(String),
}

/// An operation in progress.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// `rebase`, `am`, `merge`, `cherry-pick`, `revert` or `bisect`.
    pub kind: &'static str,
    /// Current step and total, when git records them (rebase, am).
    pub step: Option<(u32, u32)>,
}

/// File counts. `None` means "unknown" (budget exhausted or index unsupported).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Counts {
    /// Paths with changes staged for commit.
    pub staged: Option<u32>,
    /// Tracked paths modified in the working tree (including type and mode changes and `add -N`).
    pub modified: Option<u32>,
    /// Tracked paths deleted from the working tree.
    pub deleted: Option<u32>,
    /// Untracked paths (an untracked directory counts once, like `git status`).
    pub untracked: Option<u32>,
    /// Paths with unresolved merge conflicts.
    pub conflicted: Option<u32>,
}

impl Counts {
    /// True when anything is known to differ from HEAD.
    pub fn dirty(&self) -> bool {
        [
            self.staged,
            self.modified,
            self.deleted,
            self.untracked,
            self.conflicted,
        ]
        .iter()
        .any(|c| c.is_some_and(|n| n > 0))
    }
}

/// Everything the prompt shows about a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitStatus {
    /// Branch or detached commit.
    pub head: HeadInfo,
    /// Commit HEAD resolves to.
    pub oid: Option<Oid>,
    /// Display name of the upstream (`origin/main`).
    pub upstream: Option<String>,
    /// An upstream is configured but its ref does not exist.
    pub upstream_gone: bool,
    /// Commits `(ahead, behind)` of the upstream; `None` without upstream or when too far to count.
    pub ahead_behind: Option<(u32, u32)>,
    /// The upstream exists but the walk hit the commit cap.
    pub ahead_behind_capped: bool,
    /// Merge, rebase, ... in progress.
    pub state: Option<State>,
    /// Number of stash entries.
    pub stash: u32,
    /// File counts.
    pub counts: Counts,
}

/// Knobs for [`status`].
#[derive(Debug, Clone)]
pub struct Options {
    /// Total time allowed for the file-count phases.
    pub budget: Duration,
    /// Compute file counts at all (otherwise only branch, upstream, state and stash).
    pub files: bool,
    /// Walk the working tree for untracked files.
    pub untracked: bool,
    /// Worker threads for the file phases (1 = none spawned).
    pub threads: usize,
    /// Most commits visited when counting ahead/behind.
    pub commit_cap: usize,
}

impl Default for Options {
    fn default() -> Self {
        let threads = std::thread::available_parallelism()
            .map_or(2, |n| n.get())
            .min(8);
        Options {
            budget: Duration::from_millis(150),
            files: true,
            untracked: true,
            threads,
            commit_cap: 2000,
        }
    }
}

/// Reads the status of `repo`.
pub fn status(repo: &Repo, opts: &Options) -> GitStatus {
    let deadline = Instant::now() + opts.budget;
    let cfg = Config::load(repo);
    let odb = Odb::open(repo);
    let (head, oid) = head_info(repo);
    let mut st = GitStatus {
        head,
        oid,
        upstream: None,
        upstream_gone: false,
        ahead_behind: None,
        ahead_behind_capped: false,
        state: repo_state(repo),
        stash: stash_count(repo),
        counts: Counts::default(),
    };
    fill_upstream(repo, &cfg, &odb, opts, &mut st);
    if opts.files {
        st.counts = file_counts(repo, &cfg, &odb, opts, st.oid.as_ref(), deadline);
    }
    st
}

fn head_info(repo: &Repo) -> (HeadInfo, Option<Oid>) {
    match read_head(repo) {
        Some(Head::Detached(oid)) => (HeadInfo::Detached(oid), Some(oid)),
        Some(Head::Symbolic(name)) => {
            let short = name
                .strip_prefix("refs/heads/")
                .unwrap_or(&name)
                .to_string();
            match resolve(repo, &name) {
                Some(oid) => (HeadInfo::Branch(short), Some(oid)),
                None => (HeadInfo::Unborn(short), None),
            }
        }
        None => (HeadInfo::Unborn(String::new()), None),
    }
}

/// Local ref that tracks `merge` on `remote`, following the remote's fetch refspecs.
fn tracking_ref(cfg: &Config, remote: &str, merge: &str) -> String {
    if remote == "." {
        return merge.to_string();
    }
    for spec in cfg.get_all("remote", Some(remote), "fetch") {
        let spec = spec.trim_start_matches('+');
        let Some((src, dst)) = spec.split_once(':') else {
            continue;
        };
        match (src.strip_suffix('*'), dst.strip_suffix('*')) {
            (Some(sp), Some(dp)) => {
                if let Some(rest) = merge.strip_prefix(sp) {
                    return format!("{dp}{rest}");
                }
            }
            _ if src == merge => return dst.to_string(),
            _ => {}
        }
    }
    format!(
        "refs/remotes/{remote}/{}",
        merge.strip_prefix("refs/heads/").unwrap_or(merge)
    )
}

fn fill_upstream(repo: &Repo, cfg: &Config, odb: &Odb, opts: &Options, st: &mut GitStatus) {
    let (HeadInfo::Branch(branch) | HeadInfo::Unborn(branch)) = &st.head else {
        return;
    };
    let (Some(remote), Some(merge)) = (
        cfg.get("branch", Some(branch), "remote"),
        cfg.get("branch", Some(branch), "merge"),
    ) else {
        return;
    };
    let tracking = tracking_ref(cfg, remote, merge);
    let short = tracking
        .strip_prefix("refs/remotes/")
        .or_else(|| tracking.strip_prefix("refs/heads/"))
        .unwrap_or(&tracking);
    st.upstream = Some(short.to_string());
    let Some(up) = resolve(repo, &tracking) else {
        st.upstream_gone = true;
        return;
    };
    let Some(head) = st.oid else { return };
    match ahead_behind(odb, &head, &up, opts.commit_cap) {
        Some(ab) => st.ahead_behind = Some(ab),
        None => st.ahead_behind_capped = true,
    }
}

fn read_number(path: PathBuf) -> Option<u32> {
    fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// Detects an in-progress rebase, merge, cherry-pick, revert, am or bisect.
fn repo_state(repo: &Repo) -> Option<State> {
    let g = &repo.git_dir;
    if g.join("rebase-merge").is_dir() {
        let step =
            read_number(g.join("rebase-merge/msgnum")).zip(read_number(g.join("rebase-merge/end")));
        return Some(State {
            kind: "rebase",
            step,
        });
    }
    if g.join("rebase-apply").is_dir() {
        let step =
            read_number(g.join("rebase-apply/next")).zip(read_number(g.join("rebase-apply/last")));
        let kind = if g.join("rebase-apply/rebasing").exists() {
            "rebase"
        } else {
            "am"
        };
        return Some(State { kind, step });
    }
    let simple = [
        ("MERGE_HEAD", "merge"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("BISECT_LOG", "bisect"),
    ];
    simple
        .iter()
        .find(|(f, _)| g.join(f).exists())
        .map(|&(_, kind)| State { kind, step: None })
}

// ---------------------------------------------------------------------------------------------
// File counts
// ---------------------------------------------------------------------------------------------

fn file_counts(
    repo: &Repo,
    cfg: &Config,
    odb: &Odb,
    opts: &Options,
    head: Option<&Oid>,
    deadline: Instant,
) -> Counts {
    let index = match Index::read(&repo.git_dir.join("index")) {
        Ok(ix) => ix,
        Err(IndexError::Missing) => Index::empty(),
        Err(_) => return Counts::default(),
    };
    let ignore_case = cfg.get_bool("core", None, "ignorecase").unwrap_or(false);
    let mut counts = Counts {
        conflicted: Some(conflicted(&index)),
        ..Counts::default()
    };

    let head_tree = head.and_then(|h| odb.read(h)).and_then(|o| {
        (o.kind == Kind::Commit)
            .then(|| parse_commit(&o.data))
            .flatten()
    });
    if head.is_none() || head_tree.is_some() {
        let mut diff = StagedDiff {
            odb,
            index: &index,
            deadline,
            count: 0,
            failed: false,
        };
        let mut prefix = Vec::new();
        diff.dir(
            &mut prefix,
            0..index.entries.len(),
            head_tree.as_ref().map(|c| &c.tree),
            index.cache_tree.as_ref(),
        );
        counts.staged = (!diff.failed).then_some(diff.count);
    }

    let wt = Worktree {
        root: &repo.work_tree,
        index: &index,
        index_secs: index
            .mtime
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs()),
        filemode: cfg
            .get_bool("core", None, "filemode")
            .unwrap_or(!cfg!(windows)),
        autocrlf: matches!(
            cfg.get("core", None, "autocrlf")
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("true" | "input")
        ),
        deadline,
    };
    if let Some((modified, deleted)) = wt.unstaged(opts.threads) {
        counts.modified = Some(modified);
        counts.deleted = Some(deleted);
    }
    if opts.untracked {
        let walk = Walk {
            root: &repo.work_tree,
            index: &index,
            ignore_case,
            deadline,
            timed_out: AtomicBool::new(false),
        };
        counts.untracked = walk.run(base_layers(repo, cfg, ignore_case), opts.threads);
    }
    counts
}

/// Distinct paths that have a non-zero stage.
fn conflicted(index: &Index) -> u32 {
    let mut n = 0;
    let mut last: Option<&[u8]> = None;
    for e in index.entries.iter().filter(|e| e.stage != 0) {
        let p = index.path(e);
        if last != Some(p) {
            n += 1;
            last = Some(p);
        }
    }
    n
}

/// Orders names as git orders tree entries: directories compare as if their name ended with `/`.
fn cmp_names(a: &[u8], a_dir: bool, b: &[u8], b_dir: bool) -> Ordering {
    let a = a.iter().copied().chain(a_dir.then_some(b'/'));
    let b = b.iter().copied().chain(b_dir.then_some(b'/'));
    a.cmp(b)
}

/// Index vs HEAD tree.
struct StagedDiff<'a> {
    odb: &'a Odb,
    index: &'a Index,
    deadline: Instant,
    count: u32,
    failed: bool,
}

impl StagedDiff<'_> {
    fn tree(&mut self, oid: &Oid) -> Vec<TreeEntry> {
        if Instant::now() > self.deadline {
            self.failed = true;
            return Vec::new();
        }
        match self.odb.read(oid) {
            Some(o) if o.kind == Kind::Tree => parse_tree(&o.data),
            _ => {
                self.failed = true;
                Vec::new()
            }
        }
    }

    fn dir(
        &mut self,
        prefix: &mut Vec<u8>,
        range: Range<usize>,
        tree: Option<&Oid>,
        cache: Option<&CacheTree>,
    ) {
        if self.failed {
            return;
        }
        if let (Some(t), Some(c)) = (tree, cache) {
            if c.oid.as_ref() == Some(t) {
                return;
            }
        }
        let theirs = tree.map(|t| self.tree(t)).unwrap_or_default();
        let ours = self.index.children(prefix, range);
        let (mut i, mut j) = (0, 0);
        while i < theirs.len() || j < ours.len() {
            let ord = match (theirs.get(i), ours.get(j)) {
                (Some(t), Some(o)) => cmp_names(&t.name, t.is_dir(), o.name, o.is_dir),
                (Some(_), None) => Ordering::Less,
                _ => Ordering::Greater,
            };
            match ord {
                Ordering::Less => {
                    self.count_tree(&theirs[i]);
                    i += 1;
                }
                Ordering::Greater => {
                    self.count_index(&ours[j]);
                    j += 1;
                }
                Ordering::Equal => {
                    self.both(prefix, &theirs[i], &ours[j], cache);
                    i += 1;
                    j += 1;
                }
            }
        }
    }

    fn both(&mut self, prefix: &mut Vec<u8>, t: &TreeEntry, o: &Child, cache: Option<&CacheTree>) {
        if t.is_dir() {
            let keep = prefix.len();
            prefix.extend_from_slice(&t.name);
            prefix.push(b'/');
            self.dir(
                prefix,
                o.range.clone(),
                Some(&t.oid),
                cache.and_then(|c| c.child(&t.name)),
            );
            prefix.truncate(keep);
            return;
        }
        let entries = &self.index.entries[o.range.clone()];
        if entries.iter().any(|e| e.stage != 0) {
            return;
        }
        let e = &entries[0];
        if !e.intent_to_add && (e.oid != t.oid || e.mode != t.mode) {
            self.count += 1;
        }
    }

    /// Entry only in the index: added.
    fn count_index(&mut self, c: &Child) {
        self.count += self.index.entries[c.range.clone()]
            .iter()
            .filter(|e| e.stage == 0 && !e.intent_to_add)
            .count() as u32;
    }

    /// Entry only in HEAD: deleted (every file below, for a directory).
    fn count_tree(&mut self, t: &TreeEntry) {
        if !t.is_dir() {
            self.count += 1;
            return;
        }
        for sub in self.tree(&t.oid) {
            self.count_tree(&sub);
        }
    }
}

/// Index vs working tree.
struct Worktree<'a> {
    root: &'a Path,
    index: &'a Index,
    index_secs: Option<u64>,
    /// `core.filemode`: compare the executable bit (only meaningful on Unix).
    #[cfg_attr(not(unix), allow(dead_code))]
    filemode: bool,
    autocrlf: bool,
    deadline: Instant,
}

#[derive(PartialEq, Eq)]
enum Change {
    Clean,
    Modified,
    Deleted,
}

const CHUNK: usize = 64;
const MAX_HASHED_FILE: u64 = 256 << 20;

#[cfg(unix)]
fn os_path(root: &Path, rel: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    root.join(std::ffi::OsStr::from_bytes(rel))
}

#[cfg(not(unix))]
fn os_path(root: &Path, rel: &[u8]) -> PathBuf {
    root.join(String::from_utf8_lossy(rel).as_ref())
}

#[cfg(unix)]
fn name_bytes(name: &std::ffi::OsStr) -> std::borrow::Cow<'_, [u8]> {
    use std::os::unix::ffi::OsStrExt;
    std::borrow::Cow::Borrowed(name.as_bytes())
}

#[cfg(not(unix))]
fn name_bytes(name: &std::ffi::OsStr) -> std::borrow::Cow<'_, [u8]> {
    match name.to_string_lossy() {
        std::borrow::Cow::Borrowed(s) => std::borrow::Cow::Borrowed(s.as_bytes()),
        std::borrow::Cow::Owned(s) => std::borrow::Cow::Owned(s.into_bytes()),
    }
}

impl Worktree<'_> {
    /// `(modified, deleted)`, or `None` when the deadline hit first.
    fn unstaged(&self, threads: usize) -> Option<(u32, u32)> {
        let n = self.index.entries.len();
        let modified = AtomicU32::new(0);
        let deleted = AtomicU32::new(0);
        let next = AtomicUsize::new(0);
        let timed_out = AtomicBool::new(false);
        let work = || loop {
            let start = next.fetch_add(CHUNK, AtomicOrdering::Relaxed);
            if start >= n || timed_out.load(AtomicOrdering::Relaxed) {
                return;
            }
            if Instant::now() > self.deadline {
                timed_out.store(true, AtomicOrdering::Relaxed);
                return;
            }
            for e in &self.index.entries[start..(start + CHUNK).min(n)] {
                match self.check(e) {
                    Change::Clean => {}
                    Change::Modified => {
                        modified.fetch_add(1, AtomicOrdering::Relaxed);
                    }
                    Change::Deleted => {
                        deleted.fetch_add(1, AtomicOrdering::Relaxed);
                    }
                }
            }
        };
        let workers = if n < 256 { 1 } else { threads.max(1) };
        if workers == 1 {
            work();
        } else {
            std::thread::scope(|s| {
                for _ in 0..workers {
                    s.spawn(work);
                }
            });
        }
        (!timed_out.load(AtomicOrdering::Relaxed)).then(|| {
            (
                modified.load(AtomicOrdering::Relaxed),
                deleted.load(AtomicOrdering::Relaxed),
            )
        })
    }

    fn check(&self, e: &Entry) -> Change {
        if e.stage != 0 || e.mode == 0o160000 {
            return Change::Clean;
        }
        if e.intent_to_add {
            return Change::Modified;
        }
        if e.assume_valid || e.skip_worktree {
            return Change::Clean;
        }
        let path = os_path(self.root, self.index.path(e));
        let md = match fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(err)
                if matches!(
                    err.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                return Change::Deleted
            }
            Err(_) => return Change::Modified,
        };
        if md.is_dir() || !self.mode_matches(e, &md) {
            return Change::Modified;
        }
        let mtime = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        let racy = self.index_secs.is_none_or(|s| u64::from(e.mtime_s) >= s);
        if md.len() as u32 == e.size && mtime as u32 == e.mtime_s && !racy {
            return Change::Clean;
        }
        if self.content_matches(e, &path, md.len()) {
            Change::Clean
        } else {
            Change::Modified
        }
    }

    #[cfg(unix)]
    fn mode_matches(&self, e: &Entry, md: &fs::Metadata) -> bool {
        use std::os::unix::fs::PermissionsExt;
        if md.file_type().is_symlink() != (e.mode == 0o120000) {
            return false;
        }
        !self.filemode
            || e.mode == 0o120000
            || (md.permissions().mode() & 0o100 != 0) == (e.mode == 0o100755)
    }

    #[cfg(not(unix))]
    fn mode_matches(&self, _e: &Entry, _md: &fs::Metadata) -> bool {
        true
    }

    /// Hashes the file like `git hash-object` and compares with the index entry.
    fn content_matches(&self, e: &Entry, path: &Path, len: u64) -> bool {
        if len > MAX_HASHED_FILE {
            return false;
        }
        let data = if e.mode == 0o120000 {
            link_target(path)
        } else {
            fs::read(path).ok()
        };
        let Some(data) = data else { return false };
        if blob_oid(&data) == e.oid {
            return true;
        }
        // With core.autocrlf the index holds LF text while the file has CRLF.
        self.autocrlf
            && e.mode != 0o120000
            && data.windows(2).any(|w| w == b"\r\n")
            && blob_oid(&crlf_to_lf(&data)) == e.oid
    }
}

#[cfg(unix)]
fn link_target(path: &Path) -> Option<Vec<u8>> {
    use std::os::unix::ffi::OsStrExt;
    fs::read_link(path)
        .ok()
        .map(|p| p.as_os_str().as_bytes().to_vec())
}

#[cfg(not(unix))]
fn link_target(path: &Path) -> Option<Vec<u8>> {
    fs::read_link(path)
        .ok()
        .map(|p| p.to_string_lossy().into_owned().into_bytes())
}

/// Object id of `data` stored as a blob.
pub fn blob_oid(data: &[u8]) -> Oid {
    let mut h = Sha1::new();
    h.update(format!("blob {}\0", data.len()).as_bytes());
    h.update(data);
    h.finish()
}

fn crlf_to_lf(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for (i, &b) in data.iter().enumerate() {
        if b == b'\r' && data.get(i + 1) == Some(&b'\n') {
            continue;
        }
        out.push(b);
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Untracked files
// ---------------------------------------------------------------------------------------------

struct Job {
    /// Directory relative to the work tree root: empty, or ending with `/`.
    rel: Vec<u8>,
    /// Index entries below that directory.
    range: Range<usize>,
    layers: Layers,
}

struct Walk<'a> {
    root: &'a Path,
    index: &'a Index,
    ignore_case: bool,
    deadline: Instant,
    timed_out: AtomicBool,
}

/// How a name is tracked in one directory.
#[derive(Default)]
struct Tracked {
    dir: Option<Range<usize>>,
}

fn fold(name: &[u8], ignore_case: bool) -> Vec<u8> {
    if ignore_case {
        name.to_ascii_lowercase()
    } else {
        name.to_vec()
    }
}

fn load_ignore(dir: &Path, rel: &[u8], ignore_case: bool, layers: &mut Layers) {
    if let Ok(text) = fs::read_to_string(dir.join(".gitignore")) {
        let f = IgnoreFile::parse(rel, &text, ignore_case);
        if !f.is_empty() {
            layers.push(Arc::new(f));
        }
    }
}

impl Walk<'_> {
    /// Counts untracked paths; `None` when the deadline hit.
    fn run(&self, layers: Layers, threads: usize) -> Option<u32> {
        let root_job = Job {
            rel: Vec::new(),
            range: 0..self.index.entries.len(),
            layers,
        };
        let total = AtomicU32::new(0);
        let queue = Mutex::new(vec![root_job]);
        let pending = AtomicUsize::new(1);
        let work = || loop {
            if self.timed_out.load(AtomicOrdering::Relaxed) {
                return;
            }
            let job = queue.lock().ok().and_then(|mut q| q.pop());
            let Some(job) = job else {
                if pending.load(AtomicOrdering::Acquire) == 0 {
                    return;
                }
                std::thread::yield_now();
                continue;
            };
            let mut sub = Vec::new();
            total.fetch_add(self.scan_dir(&job, &mut sub), AtomicOrdering::Relaxed);
            pending.fetch_add(sub.len(), AtomicOrdering::AcqRel);
            if let Ok(mut q) = queue.lock() {
                q.extend(sub);
            }
            pending.fetch_sub(1, AtomicOrdering::AcqRel);
        };
        let workers = if self.index.entries.len() < 256 {
            1
        } else {
            threads.max(1)
        };
        if workers == 1 {
            work();
        } else {
            std::thread::scope(|s| {
                for _ in 0..workers {
                    s.spawn(work);
                }
            });
        }
        (!self.timed_out.load(AtomicOrdering::Relaxed)).then(|| total.load(AtomicOrdering::Relaxed))
    }

    fn expired(&self) -> bool {
        if Instant::now() > self.deadline {
            self.timed_out.store(true, AtomicOrdering::Relaxed);
        }
        self.timed_out.load(AtomicOrdering::Relaxed)
    }

    /// One directory level: counts its untracked entries and queues its tracked sub-directories.
    fn scan_dir(&self, job: &Job, sub: &mut Vec<Job>) -> u32 {
        if self.expired() {
            return 0;
        }
        let dir = os_path(self.root, &job.rel);
        let mut layers = job.layers.clone();
        load_ignore(&dir, &job.rel, self.ignore_case, &mut layers);
        let mut tracked: HashMap<Vec<u8>, Tracked> = HashMap::new();
        for c in self.index.children(&job.rel, job.range.clone()) {
            let t = tracked.entry(fold(c.name, self.ignore_case)).or_default();
            if c.is_dir {
                t.dir = Some(c.range);
            }
        }
        let Ok(rd) = fs::read_dir(&dir) else { return 0 };
        let mut count = 0;
        for entry in rd.filter_map(Result::ok) {
            let name = entry.file_name();
            let name = name_bytes(&name);
            if name.as_ref() == b".git" {
                continue;
            }
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
            if let Some(t) = tracked.get(&fold(&name, self.ignore_case)) {
                if let (true, Some(range)) = (is_dir, &t.dir) {
                    let mut rel = job.rel.clone();
                    rel.extend_from_slice(&name);
                    rel.push(b'/');
                    sub.push(Job {
                        rel,
                        range: range.clone(),
                        layers: layers.clone(),
                    });
                }
                continue;
            }
            let mut rel = job.rel.clone();
            rel.extend_from_slice(&name);
            if is_ignored(&layers, &rel, is_dir) {
                continue;
            }
            if !is_dir || self.untracked_dir(&mut rel, &layers) {
                count += 1;
            }
        }
        count
    }

    /// An untracked directory counts when it is a nested repository or holds a non-ignored file.
    fn untracked_dir(&self, rel: &mut Vec<u8>, layers: &Layers) -> bool {
        let dir = os_path(self.root, rel);
        if dir.join(".git").symlink_metadata().is_ok() {
            return true;
        }
        rel.push(b'/');
        let found = self.has_untracked(&dir, rel, layers);
        rel.pop();
        found
    }

    fn has_untracked(&self, dir: &Path, rel: &mut Vec<u8>, layers: &Layers) -> bool {
        if self.expired() {
            return false;
        }
        let mut layers = layers.clone();
        load_ignore(dir, rel, self.ignore_case, &mut layers);
        let Ok(rd) = fs::read_dir(dir) else {
            return false;
        };
        for entry in rd.filter_map(Result::ok) {
            let name = entry.file_name();
            let name = name_bytes(&name);
            if name.as_ref() == b".git" {
                continue;
            }
            let keep = rel.len();
            rel.extend_from_slice(&name);
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
            let hit =
                !is_ignored(&layers, rel, is_dir) && (!is_dir || self.untracked_dir(rel, &layers));
            rel.truncate(keep);
            if hit {
                return true;
            }
        }
        false
    }
}
