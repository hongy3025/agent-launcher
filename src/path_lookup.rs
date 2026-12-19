use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::LauncherError;

#[cfg(windows)]
const ALLOWED_PATHEXT: &[&str] = &[".COM", ".EXE", ".BAT", ".CMD"];

#[cfg(windows)]
fn normalize_for_fallback_compare(path: &Path) -> String {
    let s = path.to_string_lossy();
    let without_unc = s.strip_prefix(r"\\?\").unwrap_or(&s);
    without_unc.trim_end_matches(['\\', '/']).to_ascii_lowercase()
}

fn is_same_dir(self_dir: &Path, self_canon: Option<&Path>, candidate: &Path) -> bool {
    if self_dir == candidate
        || self_canon.is_some_and(|sc| {
            sc == candidate || fs::canonicalize(candidate).is_ok_and(|cc| sc == cc)
        })
    {
        return true;
    }
    #[cfg(windows)]
    if normalize_for_fallback_compare(self_dir) == normalize_for_fallback_compare(candidate) {
        return true;
    }
    false
}

#[cfg(windows)]
fn executable_extensions(pathext: Option<&OsStr>) -> Vec<String> {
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

#[cfg(windows)]
fn probe_windows(mut path: PathBuf, exts: &[String]) -> Option<PathBuf> {
    if path.extension().is_some() {
        return path.is_file().then_some(path);
    }
    for ext in exts {
        path.set_extension(&ext[1..]);
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

#[cfg(unix)]
fn probe_unix(path: PathBuf, launcher: Option<&fs::Metadata>) -> Option<PathBuf> {
    use rustix::fs::{Access, AtFlags, CWD, accessat};
    use std::os::unix::fs::MetadataExt;

    let file = fs::metadata(&path).ok()?;
    // Another PATH entry (or an explicit path) may link back to this launcher.
    if !file.is_file()
        || launcher.is_some_and(|exe| exe.dev() == file.dev() && exe.ino() == file.ino())
    {
        return None;
    }
    accessat(CWD, &path, Access::EXEC_OK, AtFlags::EACCESS).ok()?;
    Some(path)
}

fn search_dirs<'a>(path_var: &'a OsStr, self_dir: &'a Path) -> impl Iterator<Item = PathBuf> + 'a {
    let self_canon = fs::canonicalize(self_dir).ok();
    std::env::split_paths(path_var).filter_map(move |mut dir| {
        if dir.as_os_str().is_empty() {
            if cfg!(windows) {
                return None;
            }
            dir.push(".");
        }
        (!is_same_dir(self_dir, self_canon.as_deref(), &dir)).then_some(dir)
    })
}

pub fn resolve_command(
    command: &str,
    self_dir: &Path,
    path_var: Option<&OsStr>,
    #[cfg(windows)] pathext: Option<&OsStr>,
) -> Result<PathBuf, LauncherError> {
    #[cfg(windows)]
    let exts = executable_extensions(pathext);
    #[cfg(windows)]
    let probe = |path| probe_windows(path, &exts);
    #[cfg(unix)]
    let launcher = std::env::current_exe().and_then(fs::metadata).ok();
    #[cfg(unix)]
    let probe = |path| probe_unix(path, launcher.as_ref());

    let found = if command.contains(std::path::is_separator) {
        let target = std::path::absolute(command).unwrap_or_else(|_| PathBuf::from(command));
        probe(target)
    } else {
        path_var.and_then(|path| {
            search_dirs(path, self_dir).find_map(|dir| probe(dir.join(command)))
        })
    };
    found.ok_or_else(|| LauncherError::CommandNotFound {
        command: command.to_string(),
        self_dir: self_dir.to_path_buf(),
    })
}

pub fn strip_dir_from_path(path_var: &OsStr, self_dir: &Path) -> Option<OsString> {
    std::env::join_paths(search_dirs(path_var, self_dir)).ok()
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

    #[cfg(windows)]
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

        let found = resolve_command("codex", &self_dir, Some(&path_var), Some(pathext)).unwrap();
        assert_eq!(
            found.to_string_lossy().to_ascii_lowercase(),
            real_cmd.to_string_lossy().to_ascii_lowercase()
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(windows)]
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

        let found = resolve_command("tool", &self_dir, Some(&path_var), Some(pathext)).unwrap();
        assert_eq!(
            found.to_string_lossy().to_ascii_lowercase(),
            bat.to_string_lossy().to_ascii_lowercase()
        );

        let found_explicit =
            resolve_command("tool.exe", &self_dir, Some(&path_var), Some(pathext)).unwrap();
        assert_eq!(found_explicit, exe);

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn skips_aliases_of_self_and_non_executable_files() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let root = temp_dir("unix_path");
        let shims = root.join("shims");
        let alias = root.join("alias");
        let first = root.join("first");
        let real = root.join("real");
        for dir in [&shims, &first, &real] {
            fs::create_dir(dir).unwrap();
        }
        symlink(&shims, &alias).unwrap();
        symlink("/bin/false", shims.join("tool")).unwrap();
        fs::write(first.join("tool"), b"not executable").unwrap();
        fs::set_permissions(first.join("tool"), fs::Permissions::from_mode(0o644)).unwrap();
        symlink("/bin/false", first.join("tool.EXE")).unwrap();
        symlink(std::env::current_exe().unwrap(), first.join("alias")).unwrap();
        symlink("/bin/true", real.join("alias")).unwrap();
        let target = real.join("tool");
        symlink("/bin/true", &target).unwrap();
        let path = std::env::join_paths([&alias, &first, &real]).unwrap();
        assert_eq!(resolve_command("tool", &shims, Some(&path)).unwrap(), target);
        assert_eq!(
            resolve_command("alias", &shims, Some(&path)).unwrap(),
            real.join("alias")
        );
        assert_eq!(
            strip_dir_from_path(&path, &shims).unwrap(),
            std::env::join_paths([&first, &real]).unwrap()
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn returns_not_found_when_only_in_self_dir() {
        let root = temp_dir("not_found");
        let self_dir = root.join("self");
        fs::create_dir_all(&self_dir).unwrap();
        #[cfg(windows)]
        fs::write(self_dir.join("codex.exe"), b"self").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("/bin/true", self_dir.join("codex")).unwrap();

        let path_var = std::env::join_paths([&self_dir]).unwrap();
        let err = resolve_command(
            "codex",
            &self_dir,
            Some(&path_var),
            #[cfg(windows)]
            None,
        )
        .unwrap_err();
        assert!(matches!(err, LauncherError::CommandNotFound { .. }));

        let _ = fs::remove_dir_all(&root);
    }
}
