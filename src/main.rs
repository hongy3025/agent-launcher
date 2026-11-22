mod config;
mod error;
mod identity;
mod path_lookup;
mod runner;

use std::ffi::OsString;
use std::process;

use config::{
    find_config_path, load_config, resolve_command_name, resolve_environments, resolve_prefix_args,
};
use error::LauncherError;
use identity::{LaunchMode, resolve_identity};
use path_lookup::{resolve_command, strip_dir_from_path};
use runner::{build_command, run_child};

fn usage_text() -> &'static str {
    "agent-launcher: native Windows PATH wrapper for CLI agents\n\n\
     Usage:\n  \
       1. Copy agent-launcher.exe to <group>.exe (or <group>!.exe for bypass mode)\n     \
          in a directory listed early in PATH.\n  \
       2. Create agent-launcher.yaml (or .yml) in the same directory.\n  \
       3. Run <group> [args...] to inject configured args/env and launch the real binary.\n     \
          Run <group>! [args...] to bypass args/env injection and pass through directly."
}

fn run() -> Result<i32, LauncherError> {
    let exe_path = std::env::current_exe().map_err(LauncherError::CurrentExe)?;
    let identity = resolve_identity(&exe_path)?;

    let config_path = find_config_path(&identity.self_dir);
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
                return Err(LauncherError::ConfigNotFound(identity.self_dir.clone()));
            };
            let Some((_, group_cfg)) = matched_group else {
                return Err(LauncherError::GroupNotFound {
                    group: identity.group_name.clone(),
                    config_path: cfg_path.clone(),
                });
            };
            let cmd_name = resolve_command_name(group_cfg, &identity.group_name).to_string();
            let prefix = resolve_prefix_args(group_cfg.args.as_ref());
            let env_pairs = resolve_environments(group_cfg.environments.as_ref())?;
            (cmd_name, prefix, env_pairs)
        }
        LaunchMode::Bypass => {
            let cmd_name = matched_group
                .map(|(_, g)| resolve_command_name(g, &identity.group_name).to_string())
                .unwrap_or_else(|| identity.group_name.clone());
            (cmd_name, Vec::new(), Vec::new())
        }
    };

    let caller_args: Vec<String> = std::env::args().skip(1).collect();
    let mut final_args = Vec::with_capacity(prefix_args.len() + caller_args.len());
    final_args.extend(prefix_args);
    final_args.extend(caller_args);

    let path_var = std::env::var_os("PATH");
    let pathext = std::env::var_os("PATHEXT");
    let cwd = std::env::current_dir().ok();

    let resolved_path = resolve_command(
        &command_name,
        &identity.self_dir,
        path_var.as_deref(),
        pathext.as_deref(),
        cwd.as_deref(),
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

    if std::env::var_os("AGENT_LAUNCHER_DEBUG").is_some_and(|v| v == "1") {
        let env_keys: Vec<&str> = envs.iter().map(|(k, _)| k.as_str()).collect();
        eprintln!(
            "[agent-launcher] mode={} group={} target={} args={:?} env_keys={:?}",
            identity.mode.as_str(),
            identity.group_name,
            resolved_path.display(),
            final_args,
            env_keys
        );
    }

    let cmd = build_command(&resolved_path, &final_args, &envs, override_path.as_deref());
    run_child(cmd, &resolved_path)
}

fn main() {
    match run() {
        Ok(code) => process::exit(code),
        Err(err) => {
            eprintln!("agent-launcher: {err}");
            process::exit(err.exit_code());
        }
    }
}
