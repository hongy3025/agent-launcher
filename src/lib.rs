mod config;
pub mod error;
mod identity;
mod path_lookup;
mod runner;

use std::ffi::OsString;

use config::{
    config_search_dirs, find_config_path_with_home, home_dir, load_config, resolve_command_name,
    resolve_environments, resolve_prefix_args,
};
use error::LauncherError;
use identity::{LaunchMode, current_identity};
use path_lookup::{resolve_command, strip_dir_from_path};
use runner::{build_command, run_child};

#[cfg(windows)]
fn usage_text() -> &'static str {
    "agent-launcher: native Windows PATH wrapper for CLI agents\n\n\
     Usage:\n  \
       1. Copy agent-launcher.exe (or agent-launcher-gui.exe for GUI apps) to <group>.exe\n     \
          (or <group>!.exe for bypass mode) in a directory listed early in PATH.\n  \
       2. Create ~/agent-launcher.yaml (or .yml), or in the same directory as fallback.\n  \
       3. Run <group> [args...] to inject configured args/env and launch the real binary.\n     \
          Run <group>! [args...] to bypass args/env injection and pass through directly."
}

#[cfg(unix)]
fn usage_text() -> &'static str {
    "Usage:\n  \
       1. Copy or symlink agent-launcher to <group> or <group>! in a directory early in PATH.\n  \
       2. Create ~/agent-launcher.yaml (or .yml), or beside the copy or symlink as fallback.\n  \
       3. Run <group> [args...] to inject args/env, or <group>! [args...] to bypass them.\n  \
       Use agent-launcher-gui instead to start a background program."
}

pub fn run_with_mode(gui_mode: bool) -> Result<i32, LauncherError> {
    let identity = current_identity()?;

    let home = home_dir();
    let config_path = find_config_path_with_home(&identity.self_dir, home.as_deref());
    let config = match &config_path {
        Some(path) => Some(load_config(path)?),
        None => None,
    };

    let matched_group = config
        .as_ref()
        .and_then(|cfg| cfg.find_group(&identity.group_name));

    if identity.is_default_exe_name && matched_group.is_none() {
        return Err(LauncherError::Usage(usage_text().to_string()));
    }

    let (command_name, prefix_args, envs) = match identity.mode {
        LaunchMode::Managed => {
            let Some(cfg_path) = config_path.as_ref() else {
                let searched = config_search_dirs(&identity.self_dir, home.as_deref())
                    .into_iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                return Err(LauncherError::ConfigNotFound { searched });
            };
            let Some(group_cfg) = matched_group else {
                return Err(LauncherError::GroupNotFound {
                    group: identity.group_name.clone(),
                    config_path: cfg_path.clone(),
                });
            };
            let cmd_name = resolve_command_name(group_cfg, &identity.group_name);
            let prefix = resolve_prefix_args(group_cfg.args.as_ref())?;
            let env_pairs = resolve_environments(group_cfg.environments.as_ref())?;
            (cmd_name, prefix, env_pairs)
        }
        LaunchMode::Bypass => {
            let cmd_name = matched_group
                .map(|g| resolve_command_name(g, &identity.group_name))
                .unwrap_or(&identity.group_name);
            (cmd_name, Vec::new(), Vec::new())
        }
    };

    let path_var = std::env::var_os("PATH");
    let resolved_path = resolve_command(
        command_name,
        &identity.self_dir,
        path_var.as_deref(),
        #[cfg(windows)]
        std::env::var_os("PATHEXT").as_deref(),
    )?;

    let override_path: Option<OsString> = if std::env::var_os("AGENT_LAUNCHER_STRIP_SELF_PATH")
        .is_some_and(|v| v == "1")
    {
        path_var
            .as_deref()
            .and_then(|pv| strip_dir_from_path(pv, &identity.self_dir))
    } else {
        None
    };

    let mut cmd = build_command(&resolved_path, &envs, override_path.as_deref(), gui_mode);
    let wrapper_args = cmd.get_args().len();
    cmd.args(prefix_args).args(std::env::args_os().skip(1));

    if std::env::var_os("AGENT_LAUNCHER_DEBUG").is_some_and(|v| v == "1") {
        let env_keys: Vec<&str> = envs.iter().map(|(k, _)| k.as_str()).collect();
        eprintln!(
            "[agent-launcher] mode={} group={} gui={} config={} target={} args={:?} env_keys={:?}",
            identity.mode.as_str(),
            identity.group_name,
            gui_mode,
            config_path
                .as_deref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "<none>".to_string()),
            resolved_path.display(),
            cmd.get_args().skip(wrapper_args).collect::<Vec<_>>(),
            env_keys
        );
    }

    run_child(cmd, &resolved_path, gui_mode)
}
