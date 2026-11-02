//! Everything the prompt may show, gathered from the environment. Rendering only reads [`Facts`], so
//! themes and previews can be driven by made-up values.

use crate::git::{self, config::home, GitStatus, Repo};
use crate::sys::{self, TimeOfDay};
use std::fs;
use std::path::{Path, PathBuf};

/// A project marker (a `package.json`, a `Cargo.toml`) with an optional version hint.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Marker {
    /// Version or toolchain found in a plain file, if any.
    pub hint: Option<String>,
}

/// The state of the shell and the machine at prompt time.
#[derive(Debug, Clone, Default)]
pub struct Facts {
    /// Current directory as the shell reports it.
    pub cwd: String,
    /// The user's home directory.
    pub home: Option<String>,
    /// Git status when `cwd` is inside a repository.
    pub git: Option<GitStatus>,
    /// Exit status of the last command (0 = success).
    pub status: i32,
    /// How long the last command ran.
    pub duration_ms: Option<u64>,
    /// Background jobs of the shell.
    pub jobs: u32,
    /// Local time.
    pub time: Option<TimeOfDay>,
    /// User name.
    pub user: Option<String>,
    /// Host name.
    pub host: Option<String>,
    /// Running inside an SSH session.
    pub ssh: bool,
    /// Elevated (administrator).
    pub admin: bool,
    /// Python virtual environment or conda environment name.
    pub venv: Option<String>,
    /// Node project marker.
    pub node: Option<Marker>,
    /// Rust project marker.
    pub rust: Option<Marker>,
    /// Terminal width in columns (0 = unknown).
    pub width: usize,
}

/// What `print` was asked and what the theme needs.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// `--cwd` (default: the process working directory).
    pub cwd: Option<String>,
    /// `--status`.
    pub status: i32,
    /// `--duration-ms`.
    pub duration_ms: Option<u64>,
    /// `--jobs`.
    pub jobs: u32,
    /// `--width`.
    pub width: Option<usize>,
    /// `--time`.
    pub time: Option<TimeOfDay>,
    /// Segment names the theme will draw; others are not computed.
    pub wanted: Vec<String>,
    /// Git options; `None` skips git entirely.
    pub git: Option<git::Options>,
}

impl Request {
    fn wants(&self, name: &str) -> bool {
        self.wanted.iter().any(|w| w == name)
    }
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// Collects the facts for `req`.
pub fn collect(req: &Request) -> Facts {
    let cwd_path = req
        .cwd
        .as_ref()
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_default();
    let mut facts = Facts {
        cwd: cwd_path.to_string_lossy().into_owned(),
        home: home().map(|h| h.to_string_lossy().into_owned()),
        status: req.status,
        duration_ms: req.duration_ms,
        jobs: req.jobs,
        ..Facts::default()
    };
    facts.width = req
        .width
        .or_else(sys::console_width)
        .or_else(|| env("COLUMNS")?.parse().ok())
        .unwrap_or(0);
    if let (true, Some(opts)) = (req.wants("git"), &req.git) {
        facts.git = Repo::discover(&cwd_path).map(|repo| git::status(&repo, opts));
    }
    if req.wants("time") {
        facts.time = req.time.or_else(sys::local_time);
    }
    if req.wants("user") {
        facts.ssh = env("SSH_CONNECTION")
            .or_else(|| env("SSH_CLIENT"))
            .or_else(|| env("SSH_TTY"))
            .is_some();
        facts.user = env("USERNAME").or_else(|| env("USER"));
        facts.host = env("COMPUTERNAME")
            .or_else(|| env("HOSTNAME"))
            .or_else(hostname_file);
    }
    if req.wants("admin") {
        facts.admin = sys::is_elevated();
    }
    if req.wants("venv") {
        facts.venv = venv_name();
    }
    if req.wants("node") {
        facts.node = find_up(&cwd_path, "package.json").map(|dir| node_marker(&dir));
    }
    if req.wants("rust") {
        facts.rust = find_up(&cwd_path, "Cargo.toml").map(|dir| rust_marker(&dir));
    }
    facts
}

fn hostname_file() -> Option<String> {
    let text = fs::read_to_string("/etc/hostname").ok()?;
    Some(text.trim().to_string()).filter(|h| !h.is_empty())
}

/// Name of the active Python environment: PEP 405 prompt, the venv folder (or its project when it is
/// called `.venv`/`venv`), or the conda environment.
pub fn venv_name() -> Option<String> {
    venv_from(
        env("VIRTUAL_ENV_PROMPT"),
        env("VIRTUAL_ENV"),
        env("CONDA_DEFAULT_ENV"),
    )
}

/// [`venv_name`] over explicit values of `VIRTUAL_ENV_PROMPT`, `VIRTUAL_ENV` and `CONDA_DEFAULT_ENV`.
pub fn venv_from(
    prompt: Option<String>,
    venv: Option<String>,
    conda: Option<String>,
) -> Option<String> {
    if let Some(p) = prompt {
        let p = p
            .trim()
            .trim_start_matches('(')
            .trim_end_matches(')')
            .trim()
            .to_string();
        if !p.is_empty() {
            return Some(p);
        }
    }
    if let Some(v) = venv {
        let path = Path::new(&v);
        let base = path.file_name()?.to_string_lossy().into_owned();
        if matches!(base.as_str(), ".venv" | "venv" | "env" | ".env") {
            if let Some(project) = path.parent().and_then(Path::file_name) {
                return Some(project.to_string_lossy().into_owned());
            }
        }
        return Some(base);
    }
    conda
}

/// Directory (the start or an ancestor, up to 24 levels) that contains `file`.
pub fn find_up(start: &Path, file: &str) -> Option<PathBuf> {
    let mut dir = start.to_path_buf();
    for _ in 0..24 {
        if dir.join(file).is_file() {
            return Some(dir);
        }
        if !dir.pop() {
            return None;
        }
    }
    None
}

fn first_line(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with('#'))?;
    Some(line.to_string())
}

fn node_marker(dir: &Path) -> Marker {
    let hint = [".nvmrc", ".node-version"]
        .iter()
        .find_map(|f| first_line(&dir.join(f)))
        .map(|v| v.trim_start_matches('v').to_string())
        .or_else(|| json_string(&fs::read_to_string(dir.join("package.json")).ok()?, "node"));
    Marker {
        hint: hint.filter(|h| !h.is_empty() && h.chars().count() <= 12),
    }
}

fn rust_marker(dir: &Path) -> Marker {
    let hint = toml_string(
        &fs::read_to_string(dir.join("rust-toolchain.toml")).unwrap_or_default(),
        "channel",
    )
    .or_else(|| first_line(&dir.join("rust-toolchain")).filter(|l| !l.contains('=')))
    .or_else(|| {
        toml_string(
            &fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default(),
            "rust-version",
        )
    });
    Marker {
        hint: hint.filter(|h| !h.is_empty() && h.chars().count() <= 12),
    }
}

/// `"key": "value"` anywhere in a JSON text (enough for `engines.node`).
fn json_string(text: &str, key: &str) -> Option<String> {
    let at = text.find(&format!("\"{key}\""))?;
    let rest = text[at + key.len() + 2..]
        .trim_start()
        .strip_prefix(':')?
        .trim_start()
        .strip_prefix('"')?;
    Some(rest[..rest.find('"')?].to_string())
}

/// `key = "value"` in a TOML text.
fn toml_string(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().trim_matches('"').to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let p =
            std::env::temp_dir().join(format!("rusty-prompt-facts-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn python_environment_names() {
        let some = |s: &str| Some(s.to_string());
        assert_eq!(
            venv_from(some("(proj) "), some("/x/.venv"), None).as_deref(),
            Some("proj")
        );
        assert_eq!(
            venv_from(None, some("/work/api/.venv"), None).as_deref(),
            Some("api")
        );
        assert_eq!(
            venv_from(None, some("/envs/tools"), None).as_deref(),
            Some("tools")
        );
        assert_eq!(venv_from(None, None, some("base")).as_deref(), Some("base"));
        assert_eq!(venv_from(None, None, None), None);
    }

    #[test]
    fn json_and_toml_helpers() {
        assert_eq!(
            json_string("{\"engines\": {\"node\": \">=18.0\"}}", "node"),
            Some(">=18.0".into())
        );
        assert_eq!(json_string("{}", "node"), None);
        assert_eq!(
            toml_string("[package]\nrust-version = \"1.75\"\n", "rust-version"),
            Some("1.75".into())
        );
        assert_eq!(
            toml_string("[toolchain]\nchannel = \"nightly\"\n", "channel"),
            Some("nightly".into())
        );
    }

    #[test]
    fn node_marker_reads_nvmrc_then_engines() {
        let d = scratch("node");
        fs::write(d.join("package.json"), "{\"engines\":{\"node\":\"20\"}}").unwrap();
        assert_eq!(node_marker(&d).hint.as_deref(), Some("20"));
        fs::write(d.join(".nvmrc"), "v22.1.0\n").unwrap();
        assert_eq!(node_marker(&d).hint.as_deref(), Some("22.1.0"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn rust_marker_reads_toolchain_files() {
        let d = scratch("rust");
        fs::write(d.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        assert_eq!(rust_marker(&d).hint, None);
        fs::write(
            d.join("rust-toolchain.toml"),
            "[toolchain]\nchannel = \"stable\"\n",
        )
        .unwrap();
        assert_eq!(rust_marker(&d).hint.as_deref(), Some("stable"));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn find_up_walks_ancestors() {
        let d = scratch("findup");
        fs::create_dir_all(d.join("a/b/c")).unwrap();
        fs::write(d.join("a/Cargo.toml"), "").unwrap();
        assert_eq!(find_up(&d.join("a/b/c"), "Cargo.toml"), Some(d.join("a")));
        assert_eq!(find_up(&d.join("a/b/c"), "nope.toml"), None);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn collect_computes_only_what_is_wanted() {
        let d = scratch("collect");
        fs::write(d.join("Cargo.toml"), "").unwrap();
        let req = Request {
            cwd: Some(d.to_string_lossy().into_owned()),
            wanted: vec!["rust".into()],
            status: 3,
            ..Request::default()
        };
        let f = collect(&req);
        assert!(f.rust.is_some() && f.node.is_none() && f.git.is_none() && f.time.is_none());
        assert_eq!(f.status, 3);
        let _ = fs::remove_dir_all(&d);
    }
}
