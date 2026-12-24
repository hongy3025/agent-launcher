use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

const CLI: &str = env!("CARGO_BIN_EXE_agent-launcher");
const GUI: &str = env!("CARGO_BIN_EXE_agent-launcher-gui");

struct TempWorkspace {
    root: PathBuf,
    home_dir: PathBuf,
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
        let home_dir = root.join("home");
        let self_dir = root.join("shims");
        let real_dir = root.join("real");
        fs::create_dir_all(&home_dir).unwrap();
        fs::create_dir_all(&self_dir).unwrap();
        fs::create_dir_all(&real_dir).unwrap();
        Self {
            root,
            home_dir,
            self_dir,
            real_dir,
        }
    }

    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut cmd = Command::new(program);
        cmd.env("HOME", &self.home_dir);
        #[cfg(windows)]
        cmd.env("USERPROFILE", &self.home_dir);
        cmd
    }

    fn path_env(&self) -> std::ffi::OsString {
        let existing = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![self.self_dir.clone(), self.real_dir.clone()];
        paths.extend(std::env::split_paths(&existing));
        std::env::join_paths(paths).unwrap()
    }

    fn install_shim(&self, binary: &str, name: &str) -> PathBuf {
        let shim = self
            .self_dir
            .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        // Avoid racing a writable executable copy with parallel process launches (ETXTBSY).
        #[cfg(target_os = "linux")]
        std::os::unix::fs::symlink(binary, &shim).unwrap();
        #[cfg(not(target_os = "linux"))]
        fs::copy(binary, &shim).unwrap();
        shim
    }

    #[cfg(unix)]
    fn script(&self, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let path = self.real_dir.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[cfg(windows)]
#[test]
fn managed_mode_injects_args_env_and_forwards_exit_code() {
    let ws = TempWorkspace::new("managed");
    let shim_exe = ws.install_shim(CLI, "mytool");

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

    let output = ws
        .command(&shim_exe)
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

#[cfg(target_os = "linux")]
#[test]
fn symlinks_select_dotted_group_and_pass_through_raw_arguments() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let ws = TempWorkspace::new("linux_link");
    for name in ["Tool.v2", "Tool.v2!"] {
        ws.install_shim(CLI, name);
    }
    fs::write(
        ws.self_dir.join("agent-launcher.yaml"),
        r#"
Tool.v2:
  command: probe
  args: --prefix 'hello world' $@
  environments:
    TEST_INJECTED: a=b
"#,
    )
    .unwrap();
    ws.script("probe", r#"printf '%s\n' "$TEST_INJECTED" "$#" "$@"; exit 42"#);

    let run = |name| {
        ws.command(name)
            .arg(OsStr::from_bytes(b"caller\xff"))
            .env("PATH", ws.path_env())
            .env_remove("TEST_INJECTED")
            .output()
            .unwrap()
    };
    let managed = run("Tool.v2");
    assert_eq!(managed.status.code(), Some(42));
    assert_eq!(managed.stdout, b"a=b\n3\n--prefix\nhello world\ncaller\xff\n");
    let direct = run("Tool.v2!");
    assert_eq!(direct.status.code(), Some(42));
    assert_eq!(direct.stdout, b"\n1\ncaller\xff\n");
}

#[cfg(unix)]
#[test]
fn explicit_path_preserves_signal_termination() {
    use std::os::unix::process::ExitStatusExt;

    let ws = TempWorkspace::new("signal");
    let shim = ws.install_shim(CLI, "tool");
    fs::write(
        ws.self_dir.join("agent-launcher.yml"),
        "tool:\n  command: /bin/sh\n",
    )
    .unwrap();
    let status = ws
        .command(shim)
        .args(["-c", "kill -TERM $$"])
        .status()
        .unwrap();
    assert_eq!(status.signal(), Some(15));
}

#[cfg(windows)]
#[test]
fn bypass_mode_uses_config_command_but_skips_args_and_env() {
    let ws = TempWorkspace::new("bypass_cfg");
    let shim_exe = ws.install_shim(CLI, "omp!");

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

    let output = ws
        .command(&shim_exe)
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
    let shim_exe = ws.install_shim(CLI, "direct!");

    #[cfg(windows)]
    fs::write(
        ws.real_dir.join("direct.cmd"),
        "@echo off\r\necho DIRECT:%*\r\n",
    )
    .unwrap();
    #[cfg(unix)]
    ws.script("direct", r#"echo "DIRECT:$*""#);

    let output = ws
        .command(&shim_exe)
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
    let exe = ws.install_shim(CLI, "agent-launcher");

    let output = ws.command(&exe).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("Usage:"), "stderr={stderr}");
}

#[test]
fn managed_mode_errors_when_config_missing() {
    let ws = TempWorkspace::new("nocfg");
    let shim_exe = ws.install_shim(CLI, "codex");

    let output = ws
        .command(&shim_exe)
        .env("PATH", ws.path_env())
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("config file not found"), "stderr={stderr}");
}

#[test]
fn gui_launcher_injects_env_and_detaches() {
    let ws = TempWorkspace::new("gui");
    let shim_exe = ws.install_shim(GUI, "antigravity");

    let marker = ws.root.join("gui_marker.txt");
    #[cfg(windows)]
    let target = ws.real_dir.join("fake_gui.bat");
    #[cfg(unix)]
    let target = ws.script(
        "fake_gui",
        r#"printf 'ARGS:%s\nPROXY:%s\n' "$*" "$HTTPS_PROXY" > "$MARKER""#,
    );

    fs::write(
        ws.self_dir.join("agent-launcher.yml"),
        format!(
            "antigravity:\n  command: {}\n  args: --gui-flag\n  environments:\n    HTTPS_PROXY: http://127.0.0.1:7890\n",
            target.display()
        ),
    )
    .unwrap();

    #[cfg(windows)]
    fs::write(
        &target,
        format!(
            "@echo off\r\n(echo ARGS:%* & echo PROXY:%HTTPS_PROXY%) > \"{}\"\r\n",
            marker.display()
        ),
    )
    .unwrap();

    let status = ws
        .command(&shim_exe)
        .args(["--user-arg"])
        .env("PATH", ws.path_env())
        .env("MARKER", &marker)
        .status()
        .unwrap();

    assert!(status.success());

    // The launcher returns before the background process writes the marker.
    let mut content = String::new();
    for _ in 0..40 {
        if let Ok(text) = fs::read_to_string(&marker) {
            if text.contains("PROXY:") {
                content = text;
                break;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }

    assert!(content.contains("ARGS:--gui-flag --user-arg"), "content={content}");
    assert!(content.contains("PROXY:http://127.0.0.1:7890"), "content={content}");
}

#[test]
fn home_config_takes_precedence_over_self_dir_config() {
    let ws = TempWorkspace::new("home_precedence");
    let shim_exe = ws.install_shim(CLI, "mytool");

    #[cfg(windows)]
    fs::write(
        ws.real_dir.join("real_tool.bat"),
        "@echo off\r\necho SRC:%TEST_SRC%\r\n",
    )
    .unwrap();
    #[cfg(unix)]
    ws.script("real_tool.bat", r#"echo "SRC:$TEST_SRC""#);

    fs::write(
        ws.self_dir.join("agent-launcher.yaml"),
        r#"
mytool:
  command: real_tool.bat
  environments:
    TEST_SRC: self_dir
"#,
    )
    .unwrap();
    fs::write(
        ws.home_dir.join("agent-launcher.yml"),
        r#"
mytool:
  command: real_tool.bat
  environments:
    TEST_SRC: home_dir
"#,
    )
    .unwrap();

    let output = ws
        .command(&shim_exe)
        .env("PATH", ws.path_env())
        .env("AGENT_LAUNCHER_DEBUG", "1")
        .output()
        .unwrap();

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("SRC:home_dir"), "stdout={stdout}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(&format!("config={}", ws.home_dir.join("agent-launcher.yml").display())),
        "stderr={stderr}"
    );
}
