use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn launcher_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_agent-launcher"))
}

struct TempWorkspace {
    root: PathBuf,
    self_dir: PathBuf,
    real_dir: PathBuf,
}

impl TempWorkspace {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("agent_launcher_it_{name}_{nanos}"));
        let self_dir = root.join("shims");
        let real_dir = root.join("real");
        fs::create_dir_all(&self_dir).unwrap();
        fs::create_dir_all(&real_dir).unwrap();
        Self {
            root,
            self_dir,
            real_dir,
        }
    }

    fn path_env(&self) -> std::ffi::OsString {
        let existing = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![self.self_dir.clone(), self.real_dir.clone()];
        paths.extend(std::env::split_paths(&existing));
        std::env::join_paths(paths).unwrap()
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn managed_mode_injects_args_env_and_forwards_exit_code() {
    let ws = TempWorkspace::new("managed");
    let shim_exe = ws.self_dir.join("mytool.exe");
    fs::copy(launcher_bin(), &shim_exe).unwrap();

    fs::write(
        ws.self_dir.join("agent-launcher.yaml"),
        r#"
mytool:
  command: real_tool.bat
  args: --prefix "hello world" %*
  environments:
    - TEST_PROXY=http://127.0.0.1:7890
    - TEST_EQ=a=b=c
"#,
    )
    .unwrap();

    fs::write(
        ws.real_dir.join("real_tool.bat"),
        "@echo off\r\necho ARGS:%*\r\necho PROXY:%TEST_PROXY%\r\necho EQ:%TEST_EQ%\r\nexit /b 42\r\n",
    )
    .unwrap();

    let output = Command::new(&shim_exe)
        .args(["--caller", "arg1"])
        .env("PATH", ws.path_env())
        .env("AGENT_LAUNCHER_DEBUG", "1")
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(42));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("ARGS:--prefix \"hello world\" --caller arg1"), "stdout={stdout}");
    assert!(stdout.contains("PROXY:http://127.0.0.1:7890"), "stdout={stdout}");
    assert!(stdout.contains("EQ:a=b=c"), "stdout={stdout}");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("[agent-launcher] mode=managed group=mytool"), "stderr={stderr}");
}

#[test]
fn bypass_mode_uses_config_command_but_skips_args_and_env() {
    let ws = TempWorkspace::new("bypass_cfg");
    let shim_exe = ws.self_dir.join("omp!.exe");
    fs::copy(launcher_bin(), &shim_exe).unwrap();

    fs::write(
        ws.self_dir.join("agent-launcher.yml"),
        r#"
omp:
  command: omp.bat
  args: --should-not-appear
  environments:
    INJECTED_VAR: should_not_be_set
"#,
    )
    .unwrap();

    fs::write(
        ws.real_dir.join("omp.bat"),
        "@echo off\r\necho ARGS:%*\r\necho ENV:%INJECTED_VAR%\r\n",
    )
    .unwrap();

    let output = Command::new(&shim_exe)
        .args(["--only-caller"])
        .env("PATH", ws.path_env())
        .env_remove("INJECTED_VAR")
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("ARGS:--only-caller"), "stdout={stdout}");
    assert!(!stdout.contains("--should-not-appear"), "stdout={stdout}");
    assert!(!stdout.contains("should_not_be_set"), "stdout={stdout}");
}

#[test]
fn bypass_mode_works_without_config_file() {
    let ws = TempWorkspace::new("bypass_nocfg");
    let shim_exe = ws.self_dir.join("direct!.exe");
    fs::copy(launcher_bin(), &shim_exe).unwrap();

    fs::write(
        ws.real_dir.join("direct.cmd"),
        "@echo off\r\necho DIRECT:%*\r\n",
    )
    .unwrap();

    let output = Command::new(&shim_exe)
        .args(["foo", "bar"])
        .env("PATH", ws.path_env())
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("DIRECT:foo bar"), "stdout={stdout}");
}

#[test]
fn default_exe_name_without_group_prints_usage_and_exits_2() {
    let ws = TempWorkspace::new("usage");
    let exe = ws.self_dir.join("agent-launcher.exe");
    fs::copy(launcher_bin(), &exe).unwrap();

    let output = Command::new(&exe).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Usage:"), "stderr={stderr}");
}

#[test]
fn managed_mode_errors_when_config_missing() {
    let ws = TempWorkspace::new("nocfg");
    let shim_exe = ws.self_dir.join("codex.exe");
    fs::copy(launcher_bin(), &shim_exe).unwrap();

    let output = Command::new(&shim_exe)
        .env("PATH", ws.path_env())
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("config file not found"), "stderr={stderr}");
}
