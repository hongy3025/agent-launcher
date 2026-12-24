use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::error::LauncherError;

#[derive(Debug, Clone, Deserialize, Default)]
pub struct GroupConfig {
    pub command: Option<String>,
    pub args: Option<ArgsConfig>,
    pub environments: Option<EnvironmentsConfig>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum ArgsConfig {
    String(String),
    List(Vec<String>),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum ScalarValue {
    String(String),
    Int(i64),
    UInt(u64),
    Float(f64),
    Bool(bool),
}

impl ScalarValue {
    fn into_string(self) -> String {
        match self {
            ScalarValue::String(s) => s,
            ScalarValue::Int(i) => i.to_string(),
            ScalarValue::UInt(u) => u.to_string(),
            ScalarValue::Float(f) => f.to_string(),
            ScalarValue::Bool(b) => b.to_string(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum EnvironmentsConfig {
    List(Vec<String>),
    Map(BTreeMap<String, ScalarValue>),
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(transparent)]
pub struct Config {
    pub groups: BTreeMap<String, GroupConfig>,
}

impl Config {
    pub fn find_group(&self, name: &str) -> Option<&GroupConfig> {
        #[cfg(windows)]
        {
            self.groups
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v)
        }
        #[cfg(unix)]
        self.groups.get(name)
    }
}

pub fn home_dir() -> Option<PathBuf> {
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(home));
    }
    #[cfg(windows)]
    if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(profile));
    }
    None
}

pub fn config_search_dirs(self_dir: &Path, home_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::with_capacity(2);
    if let Some(home) = home_dir {
        dirs.push(home.to_path_buf());
    }
    if home_dir != Some(self_dir) {
        dirs.push(self_dir.to_path_buf());
    }
    dirs
}

pub fn find_config_path_in_dir(dir: &Path) -> Option<PathBuf> {
    for filename in ["agent-launcher.yaml", "agent-launcher.yml"] {
        let candidate = dir.join(filename);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn find_config_path_with_home(self_dir: &Path, home_dir: Option<&Path>) -> Option<PathBuf> {
    for dir in config_search_dirs(self_dir, home_dir) {
        if let Some(path) = find_config_path_in_dir(&dir) {
            return Some(path);
        }
    }
    None
}

pub fn load_config(path: &Path) -> Result<Config, LauncherError> {
    let content = fs::read_to_string(path).map_err(|source| LauncherError::ConfigRead {
        path: path.to_path_buf(),
        source,
    })?;
    if content.trim().is_empty() {
        return Ok(Config::default());
    }
    let mut value: serde_yaml::Value =
        serde_yaml::from_str(&content).map_err(|source| LauncherError::ConfigParse {
            path: path.to_path_buf(),
            source,
        })?;
    if value.is_null() {
        return Ok(Config::default());
    }
    value
        .apply_merge()
        .map_err(|source| LauncherError::ConfigParse {
            path: path.to_path_buf(),
            source,
        })?;
    serde_yaml::from_value::<Config>(value).map_err(|source| LauncherError::ConfigParse {
        path: path.to_path_buf(),
        source,
    })
}

pub fn resolve_command_name<'a>(group: &'a GroupConfig, group_name: &'a str) -> &'a str {
    match group.command.as_deref().map(str::trim) {
        Some(cmd) if !cmd.is_empty() => cmd,
        _ => group_name,
    }
}

pub fn resolve_prefix_args(args: Option<&ArgsConfig>) -> Result<Vec<String>, LauncherError> {
    Ok(match args {
        None => Vec::new(),
        Some(ArgsConfig::List(list)) => list.clone(),
        Some(ArgsConfig::String(raw)) => {
            #[cfg(windows)]
            let mut parts = winsplit::split(raw);
            #[cfg(unix)]
            let mut parts = shell_words::split(raw).map_err(|_| LauncherError::InvalidArgs)?;
            if matches!(
                parts.last().map(String::as_str),
                Some("%*" | "$*" | "$@")
            ) {
                parts.pop();
            }
            parts
        }
    })
}

pub fn resolve_environments(
    envs: Option<&EnvironmentsConfig>,
) -> Result<Vec<(String, String)>, LauncherError> {
    let Some(envs) = envs else {
        return Ok(Vec::new());
    };

    match envs {
        EnvironmentsConfig::List(items) => {
            let mut result = Vec::with_capacity(items.len());
            for item in items {
                let Some((key, val)) = item.split_once('=') else {
                    return Err(LauncherError::InvalidEnvEntry(item.clone()));
                };
                if key.is_empty() {
                    return Err(LauncherError::InvalidEnvEntry(item.clone()));
                }
                result.push((key.to_string(), val.to_string()));
            }
            Ok(result)
        }
        EnvironmentsConfig::Map(map) => {
            let mut result = Vec::with_capacity(map.len());
            for (key, val) in map {
                if key.is_empty() {
                    return Err(LauncherError::InvalidEnvEntry(format!(
                        "={}",
                        val.clone().into_string()
                    )));
                }
                result.push((key.clone(), val.clone().into_string()));
            }
            Ok(result)
        }
    }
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
        let dir = std::env::temp_dir().join(format!("agent_launcher_cfg_{name}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn config_prefers_yaml_over_yml() {
        let dir = temp_dir("priority");
        let yml = dir.join("agent-launcher.yml");
        let yaml = dir.join("agent-launcher.yaml");
        fs::write(&yml, "a: {}").unwrap();
        assert_eq!(find_config_path_in_dir(&dir).as_deref(), Some(yml.as_path()));
        fs::write(&yaml, "b: {}").unwrap();
        assert_eq!(find_config_path_in_dir(&dir).as_deref(), Some(yaml.as_path()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_prefers_home_dir_over_self_dir() {
        let home = temp_dir("home_prio_home");
        let self_dir = temp_dir("home_prio_self");
        let self_yaml = self_dir.join("agent-launcher.yaml");
        let home_yml = home.join("agent-launcher.yml");
        let home_yaml = home.join("agent-launcher.yaml");

        fs::write(&self_yaml, "a: {}").unwrap();
        assert_eq!(
            find_config_path_with_home(&self_dir, Some(&home)).as_deref(),
            Some(self_yaml.as_path())
        );

        fs::write(&home_yml, "b: {}").unwrap();
        assert_eq!(
            find_config_path_with_home(&self_dir, Some(&home)).as_deref(),
            Some(home_yml.as_path())
        );

        fs::write(&home_yaml, "c: {}").unwrap();
        assert_eq!(
            find_config_path_with_home(&self_dir, Some(&home)).as_deref(),
            Some(home_yaml.as_path())
        );

        assert_eq!(
            config_search_dirs(&self_dir, Some(&self_dir)),
            vec![self_dir.clone()]
        );
        assert_eq!(config_search_dirs(&self_dir, None), vec![self_dir.clone()]);

        let _ = fs::remove_dir_all(&home);
        let _ = fs::remove_dir_all(&self_dir);
    }

    #[test]
    fn parses_groups_with_platform_case_rules_and_fallbacks() {
        let yaml = r#"
Codex:
  command: codex
  args: --sandbox danger-full-access --model "gpt 6" %*
  environments:
    - HTTPS_PROXY=http://127.0.0.1:7890
    - TOKEN=abc=def==
agy:
  args:
    - --flag
  environments:
    HTTP_PROXY: http://127.0.0.1:7890
    PORT: 8080
"#;
        let cfg: Config = serde_yaml::from_str(yaml).unwrap();
        assert_eq!(cfg.find_group("codex").is_some(), cfg!(windows));
        let codex = cfg.find_group("Codex").unwrap();
        assert_eq!(resolve_command_name(codex, "codex"), "codex");
        assert_eq!(
            resolve_prefix_args(codex.args.as_ref()).unwrap(),
            vec!["--sandbox", "danger-full-access", "--model", "gpt 6"]
        );
        assert_eq!(
            resolve_environments(codex.environments.as_ref()).unwrap(),
            vec![
                ("HTTPS_PROXY".to_string(), "http://127.0.0.1:7890".to_string()),
                ("TOKEN".to_string(), "abc=def==".to_string()),
            ]
        );

        let agy = cfg.find_group("agy").unwrap();
        assert_eq!(resolve_command_name(agy, "AGY"), "AGY");
        assert_eq!(resolve_prefix_args(agy.args.as_ref()).unwrap(), vec!["--flag"]);
        assert_eq!(
            resolve_environments(agy.environments.as_ref()).unwrap(),
            vec![
                ("HTTP_PROXY".to_string(), "http://127.0.0.1:7890".to_string()),
                ("PORT".to_string(), "8080".to_string()),
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn posix_args_preserve_quoted_words_without_shell_expansion() {
        let args = ArgsConfig::String(r#"'' 'hello world' a\ b "$HOME" $@"#.into());
        assert_eq!(
            resolve_prefix_args(Some(&args)).unwrap(),
            ["", "hello world", "a b", "$HOME"]
        );
        let invalid = ArgsConfig::String("'unclosed".into());
        assert!(matches!(
            resolve_prefix_args(Some(&invalid)),
            Err(LauncherError::InvalidArgs)
        ));
    }

    #[test]
    fn rejects_invalid_env_list_entry() {
        let envs = EnvironmentsConfig::List(vec!["NO_EQUALS".to_string()]);
        let err = resolve_environments(Some(&envs)).unwrap_err();
        assert!(matches!(err, LauncherError::InvalidEnvEntry(_)));
    }

    #[test]
    fn supports_yaml_merge_keys_with_extra_and_override_envs() {
        let dir = temp_dir("merge");
        let cfg_path = dir.join("agent-launcher.yml");
        fs::write(
            &cfg_path,
            r#"
x-proxy-env: &proxy_env
  HTTP_PROXY: http://192.168.1.2:7890
  HTTPS_PROXY: http://192.168.1.2:7890

omp:
  command: omp
  environments:
    <<: *proxy_env
    NO_PROXY: localhost,127.0.0.1
    HTTP_PROXY: http://127.0.0.1:8888
"#,
        )
        .unwrap();

        let cfg = load_config(&cfg_path).unwrap();
        let omp = cfg.find_group("omp").unwrap();
        let envs = resolve_environments(omp.environments.as_ref()).unwrap();
        assert_eq!(
            envs,
            vec![
                ("HTTPS_PROXY".to_string(), "http://192.168.1.2:7890".to_string()),
                ("HTTP_PROXY".to_string(), "http://127.0.0.1:8888".to_string()),
                ("NO_PROXY".to_string(), "localhost,127.0.0.1".to_string()),
            ]
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
