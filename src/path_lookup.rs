use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::LauncherError;

const ALLOWED_PATHEXT: &[&str] = &[".COM", ".EXE", ".BAT", ".CMD"];

fn normalize_for_fallback_compare(path: &Path) -> String {
    let s = path.to_string_lossy();
    let without_unc = s.strip_prefix(r"\\?\").unwrap_or(&s);
    let trimmed = without_unc.trim_end_matches(['\\', '/']);
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed.to_string()
    }
}

pub fn is_same_dir(self_dir: &Path, self_canon: Option<&Path>, candidate: &Path) -> bool {
    if let (Some(sc), Ok(cc)) = (self_canon, fs::canonicalize(candidate))
        && sc == cc
    {
        return true;
    }
    normalize_for_fallback_compare(self_dir) == normalize_for_fallback_compare(candidate)
}

pub fn executable_extensions(pathext: Option<&OsStr>) -> Vec<String> {
    let mut exts = Vec::new();
    if let Some(raw) = pathext.and_then(|s| s.to_str()) {
        for part in raw.split(';') {
            let trimmed = part.trim();
            if ALLOWED_PATHEXT
                .iter()
                .any(|allowed| trimmed.eq_ignore_ascii_case(allowed))
                && !exts
                    .iter()
                    .any(|existing: &String| existing.eq_ignore_ascii_case(trimmed))
            {
                exts.push(trimmed.to_string());
            }
        }
    }

    if exts.is_empty() {
        ALLOWED_PATHEXT.iter().map(|s| (*s).to_string()).collect()
    } else {
        exts
    }
}

fn probe_in_dir(dir: &Path, command: &str, exts: &[String]) -> Option<PathBuf> {
    if Path::new(command).extension().is_some() {
        let candidate = dir.join(command);
        if candidate.is_file() {
            return Some(candidate);
        }
        return None;
    }

    for ext in exts {
        let mut filename = OsString::from(command);
        filename.push(ext);
        let candidate = dir.join(filename);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn probe_explicit_path(path: &Path, exts: &[String]) -> Option<PathBuf> {
    if path.extension().is_some() {
        return path.is_file().then(|| path.to_path_buf());
    }

    for ext in exts {
        let mut candidate = OsString::from(path.as_os_str());
        candidate.push(ext);
        let candidate_path = PathBuf::from(candidate);
        if candidate_path.is_file() {
            return Some(candidate_path);
        }
    }
    None
}

pub fn resolve_command(
    command: &str,
    self_dir: &Path,
    path_var: Option<&OsStr>,
    pathext: Option<&OsStr>,
    cwd: Option<&Path>,
) -> Result<PathBuf, LauncherError> {
    let exts = executable_extensions(pathext);

    if command.contains('\\') || command.contains('/') {
        let raw_path = Path::new(command);
        let target = if raw_path.is_relative() {
            match cwd {
                Some(base) => base.join(raw_path),
                None => raw_path.to_path_buf(),
            }
        } else {
            raw_path.to_path_buf()
        };

        return probe_explicit_path(&target, &exts).ok_or_else(|| {
            LauncherError::CommandNotFound {
                command: command.to_string(),
                self_dir: self_dir.to_path_buf(),
            }
        });
    }

    let self_canon = fs::canonicalize(self_dir).ok();

    if let Some(path_val) = path_var {
        for dir in std::env::split_paths(path_val) {
            if dir.as_os_str().is_empty() {
                continue;
            }
            if is_same_dir(self_dir, self_canon.as_deref(), &dir) {
                continue;
            }
            if let Some(found) = probe_in_dir(&dir, command, &exts) {
                return Ok(found);
            }
        }
    }

    Err(LauncherError::CommandNotFound {
        command: command.to_string(),
        self_dir: self_dir.to_path_buf(),
    })
}

pub fn strip_dir_from_path(path_var: &OsStr, self_dir: &Path) -> Option<OsString> {
    let self_canon = fs::canonicalize(self_dir).ok();
    let kept: Vec<PathBuf> = std::env::split_paths(path_var)
        .filter(|dir| !dir.as_os_str().is_empty() && !is_same_dir(self_dir, self_canon.as_deref(), dir))
        .collect();
    std::env::join_paths(kept).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("agent_launcher_path_{name}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn skips_self_dir_even_with_case_and_trailing_slash() {
        let root = temp_dir("skip_self");
        let self_dir = root.join("Shims");
        let real_dir = root.join("Real");
        fs::create_dir_all(&self_dir).unwrap();
        fs::create_dir_all(&real_dir).unwrap();

        fs::write(self_dir.join("codex.exe"), b"fake-self").unwrap();
        let real_cmd = real_dir.join("codex.cmd");
        fs::write(&real_cmd, b"@echo off").unwrap();

        let self_variant = PathBuf::from(format!("{}\\", self_dir.to_string_lossy().to_lowercase()));
        let path_var = std::env::join_paths([&self_variant, &real_dir]).unwrap();
        let pathext = OsStr::new(".PS1;.COM;.EXE;.BAT;.CMD");

        let found = resolve_command("codex", &self_dir, Some(&path_var), Some(pathext), None).unwrap();
        assert_eq!(
            found.to_string_lossy().to_ascii_lowercase(),
            real_cmd.to_string_lossy().to_ascii_lowercase()
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn respects_pathext_order_and_ignores_ps1() {
        let root = temp_dir("pathext");
        let self_dir = root.join("self");
        let real_dir = root.join("real");
        fs::create_dir_all(&self_dir).unwrap();
        fs::create_dir_all(&real_dir).unwrap();

        fs::write(real_dir.join("tool.ps1"), b"ps1").unwrap();
        let bat = real_dir.join("tool.bat");
        let exe = real_dir.join("tool.exe");
        fs::write(&bat, b"bat").unwrap();
        fs::write(&exe, b"exe").unwrap();

        let path_var = std::env::join_paths([&real_dir]).unwrap();
        let pathext = OsStr::new(".PS1;.BAT;.EXE");

        let found = resolve_command("tool", &self_dir, Some(&path_var), Some(pathext), None).unwrap();
        assert_eq!(
            found.to_string_lossy().to_ascii_lowercase(),
            bat.to_string_lossy().to_ascii_lowercase()
        );

        let found_explicit =
            resolve_command("tool.exe", &self_dir, Some(&path_var), Some(pathext), None).unwrap();
        assert_eq!(found_explicit, exe);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn returns_not_found_when_only_in_self_dir() {
        let root = temp_dir("not_found");
        let self_dir = root.join("self");
        fs::create_dir_all(&self_dir).unwrap();
        fs::write(self_dir.join("codex.exe"), b"self").unwrap();

        let path_var = std::env::join_paths([&self_dir]).unwrap();
        let err = resolve_command("codex", &self_dir, Some(&path_var), None, None).unwrap_err();
        assert!(matches!(err, LauncherError::CommandNotFound { .. }));

        let _ = fs::remove_dir_all(&root);
    }
}
