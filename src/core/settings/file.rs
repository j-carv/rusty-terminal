//! Reading and atomically replacing the config file. Std only, no OS bindings.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Why saving failed.
#[derive(Debug)]
pub enum SaveError {
    /// The file exists and is marked read-only.
    ReadOnly(PathBuf),
    /// Any other I/O failure while creating, writing or renaming.
    Io { path: PathBuf, source: io::Error },
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SaveError::ReadOnly(path) => {
                write!(f, "O arquivo é somente leitura: {}", path.display())
            }
            SaveError::Io { path, source } => {
                write!(f, "Não foi possível gravar {}: {source}", path.display())
            }
        }
    }
}

impl std::error::Error for SaveError {}

/// Where the config lives when nothing else is said: `%APPDATA%\Rusty\rusty.conf`, or
/// `$XDG_CONFIG_HOME/rusty/rusty.conf`, or `~/.config/rusty/rusty.conf`.
pub fn default_path() -> PathBuf {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty());
    if let Some(appdata) = var("APPDATA") {
        return PathBuf::from(appdata).join("Rusty").join("rusty.conf");
    }
    let base = match var("XDG_CONFIG_HOME") {
        Some(dir) => PathBuf::from(dir),
        None => PathBuf::from(var("HOME").unwrap_or_default()).join(".config"),
    };
    base.join("rusty").join("rusty.conf")
}

/// Reads the file. A missing file is an empty config (it is created on save).
pub fn load(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        other => other,
    }
}

/// Writes `text` to a temporary file next to `path` and renames it over `path`, so a reader (the
/// terminal reloading the file) never sees a half-written file. Creates missing directories.
pub fn save_atomic(path: &Path, text: &str) -> Result<(), SaveError> {
    let io_err = |source| SaveError::Io {
        path: path.to_path_buf(),
        source,
    };
    // Write through a symbolic link instead of replacing the link.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Ok(meta) = fs::metadata(&target) {
        if meta.permissions().readonly() {
            return Err(SaveError::ReadOnly(path.to_path_buf()));
        }
    }
    let dir = match target.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.to_path_buf(),
        _ => PathBuf::from("."),
    };
    fs::create_dir_all(&dir).map_err(io_err)?;
    let name = target.file_name().map_or_else(
        || "rusty.conf".to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let temp = dir.join(format!(".{name}.tmp{}", std::process::id()));
    let written = fs::write(&temp, text).and_then(|()| fs::rename(&temp, &target));
    if let Err(source) = written {
        let _ = fs::remove_file(&temp);
        return Err(io_err(source));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rusty-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_file_loads_as_empty() {
        let dir = scratch("missing");
        assert_eq!(load(&dir.join("nope.conf")).unwrap(), "");
    }

    #[test]
    fn save_creates_directories_and_replaces_the_file_without_leaving_temp_files() {
        let dir = scratch("save");
        let path = dir.join("deep").join("er").join("rusty.conf");
        save_atomic(&path, "[font]\nsize = 13\n").unwrap();
        assert_eq!(load(&path).unwrap(), "[font]\nsize = 13\n");
        save_atomic(&path, "[font]\nsize = 14\n").unwrap();
        assert_eq!(load(&path).unwrap(), "[font]\nsize = 14\n");
        let names: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "{names:?}");
    }

    #[test]
    fn read_only_file_is_reported_and_left_alone() {
        let dir = scratch("readonly");
        let path = dir.join("rusty.conf");
        fs::write(&path, "[font]\nsize = 11\n").unwrap();
        let mut perms = fs::metadata(&path).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&path, perms).unwrap();
        let err = save_atomic(&path, "[font]\nsize = 99\n").unwrap_err();
        assert!(matches!(err, SaveError::ReadOnly(_)), "{err}");
        assert!(err.to_string().contains("somente leitura"));
        assert_eq!(load(&path).unwrap(), "[font]\nsize = 11\n");
        let mut perms = fs::metadata(&path).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        fs::set_permissions(&path, perms).unwrap();
    }

    #[test]
    fn unwritable_directory_is_an_io_error() {
        let dir = scratch("iofail");
        let blocker = dir.join("file");
        fs::write(&blocker, "x").unwrap();
        let err = save_atomic(&blocker.join("sub").join("rusty.conf"), "x").unwrap_err();
        assert!(matches!(err, SaveError::Io { .. }), "{err}");
        assert!(err.to_string().contains("Não foi possível gravar"));
    }

    #[test]
    fn default_path_ends_with_the_config_name() {
        assert!(default_path().ends_with("rusty.conf"));
    }
}
