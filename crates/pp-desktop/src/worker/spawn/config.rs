use std::path::PathBuf;

use pp_protocol::is_valid_access_mode;

#[derive(Debug, Clone)]
pub struct LaunchConfig {
    pub url: Option<String>,
    pub token: Option<String>,
    pub data_dir: Option<PathBuf>,
    pub repo_dir: Option<PathBuf>,
    pub auto_spawn: bool,
    pub access_mode: Option<String>,
    pub demo_scene: Option<String>,
}

impl LaunchConfig {
    pub fn from_env_and_args() -> Self {
        let args: Vec<String> = std::env::args().collect();
        Self::from_env_and_args_with(|key| std::env::var(key).ok(), &args)
    }

    fn from_env_and_args_with(
        env_var: impl Fn(&str) -> Option<String>,
        args: &[String],
    ) -> Self {
        let mut url = env_var("PI_POCKET_URL").filter(|s| !s.is_empty());
        let mut token = env_var("PI_POCKET_TOKEN").filter(|s| !s.is_empty());
        let mut data_dir = env_var("PI_POCKET_DIR")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let mut access_mode = env_var("PI_POCKET_ACCESS").filter(|s| is_valid_access_mode(s));
        let mut repo_dir = env_var("PI_POCKET_REPO")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let mut auto_spawn = true;
        let mut demo_scene = None;

        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--url" if i + 1 < args.len() => {
                    url = Some(args[i + 1].clone());
                    i += 2;
                }
                "--token" if i + 1 < args.len() => {
                    token = Some(args[i + 1].clone());
                    i += 2;
                }
                "--data-dir" if i + 1 < args.len() => {
                    data_dir = Some(PathBuf::from(&args[i + 1]));
                    i += 2;
                }
                "--dev-repo" if i + 1 < args.len() => {
                    let value = &args[i + 1];
                    repo_dir = (!value.is_empty()).then(|| PathBuf::from(value));
                    i += 2;
                }
                arg if arg.starts_with("--dev-repo=") => {
                    let value = &arg["--dev-repo=".len()..];
                    repo_dir = (!value.is_empty()).then(|| PathBuf::from(value));
                    i += 1;
                }
                "--access" | "-a" if i + 1 < args.len() => {
                    if is_valid_access_mode(&args[i + 1]) {
                        access_mode = Some(args[i + 1].clone());
                    }
                    i += 2;
                }
                "--spawn-server" => {
                    auto_spawn = true;
                    i += 1;
                }
                "--no-auto-spawn" => {
                    auto_spawn = false;
                    i += 1;
                }
                "--demo" => {
                    demo_scene = Some(
                        args.get(i + 1)
                            .filter(|s| !s.starts_with('-'))
                            .cloned()
                            .unwrap_or_else(|| "chat".to_string()),
                    );
                    if args.get(i + 1).is_some_and(|s| !s.starts_with('-')) {
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                _ => i += 1,
            }
        }

        Self {
            url,
            token,
            data_dir,
            repo_dir,
            auto_spawn,
            access_mode,
            demo_scene,
        }
    }
}

/// The access mode of the server that this app starts: `--access` / `PI_POCKET_ACCESS`, else
/// `local`. The console's last choice (`launcher.json`, `serve-mount.json`) and an earlier choice
/// in this app are not used (SEC-01, web `docs/desktop-app.md`: "the choice is not saved").
pub(super) fn initial_access_mode(cfg: &LaunchConfig) -> String {
    cfg.access_mode
        .as_deref()
        .filter(|m| is_valid_access_mode(m))
        .unwrap_or("local")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn t00_launch_config_from_env_and_args() {
        let no_env = |_: &str| None;

        let empty_args = vec!["pi-pocket-desktop".to_string()];
        let defaults = LaunchConfig::from_env_and_args_with(no_env, &empty_args);
        assert_eq!(defaults.url, None);
        assert_eq!(defaults.token, None);
        assert_eq!(defaults.data_dir, None);
        assert_eq!(defaults.access_mode, None);
        assert_eq!(defaults.demo_scene, None);
        assert!(defaults.auto_spawn);

        let lan_args = vec![
            "pi-pocket-desktop".to_string(),
            "--access".to_string(),
            "lan".to_string(),
        ];
        let lan = LaunchConfig::from_env_and_args_with(no_env, &lan_args);
        assert_eq!(lan.access_mode.as_deref(), Some("lan"));
        assert!(lan.auto_spawn);
        assert_eq!(lan.url, None);
        assert_eq!(lan.token, None);

        let env_then_arg = LaunchConfig::from_env_and_args_with(
            |key| (key == "PI_POCKET_ACCESS").then(|| "local".to_string()),
            &lan_args,
        );
        assert_eq!(env_then_arg.access_mode.as_deref(), Some("lan"));

        let invalid_args = vec![
            "pi-pocket-desktop".to_string(),
            "--access".to_string(),
            "bogus".to_string(),
        ];
        let invalid = LaunchConfig::from_env_and_args_with(no_env, &invalid_args);
        assert_eq!(invalid.access_mode, None);
    }

    struct TempDataDir(PathBuf);

    impl TempDataDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("ppd-t03-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDataDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn cfg_with(data_dir: &TempDataDir, access_mode: Option<&str>) -> LaunchConfig {
        let args = vec!["pi-pocket-desktop".to_string()];
        let mut cfg = LaunchConfig::from_env_and_args_with(|_| None, &args);
        cfg.data_dir = Some(data_dir.0.clone());
        cfg.access_mode = access_mode.map(str::to_string);
        cfg
    }

    #[test]
    fn t03_sec01_console_launcher_choice_does_not_reach_the_managed_server() {
        let dir = TempDataDir::new();
        std::fs::write(dir.0.join("launcher.json"), r#"{"access":"cloudflare"}"#).unwrap();
        assert_eq!(initial_access_mode(&cfg_with(&dir, None)), "local");
    }

    #[test]
    fn t03_sec01_serve_mount_does_not_reach_the_managed_server() {
        let dir = TempDataDir::new();
        std::fs::write(dir.0.join("serve-mount.json"), "{}").unwrap();
        assert_eq!(initial_access_mode(&cfg_with(&dir, None)), "local");
    }

    #[test]
    fn t03_sec01_explicit_access_flag_is_used() {
        let dir = TempDataDir::new();
        std::fs::write(dir.0.join("launcher.json"), r#"{"access":"cloudflare"}"#).unwrap();
        assert_eq!(initial_access_mode(&cfg_with(&dir, Some("lan"))), "lan");
        assert_eq!(initial_access_mode(&cfg_with(&dir, Some("bogus"))), "local");
    }

    #[test]
    fn t21_sec04_launch_config_repo_dir_only_from_env_or_flag() {
        let no_env = |_: &str| None;
        let empty_args = vec!["pi-pocket-desktop".to_string()];

        // No env and no flag -> None
        let defaults = LaunchConfig::from_env_and_args_with(no_env, &empty_args);
        assert_eq!(defaults.repo_dir, None);

        // Empty PI_POCKET_REPO -> None
        let empty_env = LaunchConfig::from_env_and_args_with(
            |key| (key == "PI_POCKET_REPO").then(String::new),
            &empty_args,
        );
        assert_eq!(empty_env.repo_dir, None);

        // PI_POCKET_REPO set -> Some
        let from_env = LaunchConfig::from_env_and_args_with(
            |key| (key == "PI_POCKET_REPO").then(|| "/env/pi-pocket".to_string()),
            &empty_args,
        );
        assert_eq!(from_env.repo_dir, Some(PathBuf::from("/env/pi-pocket")));

        // --dev-repo <path> without env -> Some
        let flag_args = vec![
            "pi-pocket-desktop".to_string(),
            "--dev-repo".to_string(),
            "/flag/pi-pocket".to_string(),
        ];
        let from_flag = LaunchConfig::from_env_and_args_with(no_env, &flag_args);
        assert_eq!(from_flag.repo_dir, Some(PathBuf::from("/flag/pi-pocket")));

        // --dev-repo=<path> without env -> Some
        let eq_args = vec![
            "pi-pocket-desktop".to_string(),
            "--dev-repo=/eq/pi-pocket".to_string(),
        ];
        let from_eq_flag = LaunchConfig::from_env_and_args_with(no_env, &eq_args);
        assert_eq!(from_eq_flag.repo_dir, Some(PathBuf::from("/eq/pi-pocket")));

        // --dev-repo overrides PI_POCKET_REPO
        let override_cfg = LaunchConfig::from_env_and_args_with(
            |key| (key == "PI_POCKET_REPO").then(|| "/env/pi-pocket".to_string()),
            &flag_args,
        );
        assert_eq!(
            override_cfg.repo_dir,
            Some(PathBuf::from("/flag/pi-pocket"))
        );

        // Empty --dev-repo clears PI_POCKET_REPO
        let clear_args = vec![
            "pi-pocket-desktop".to_string(),
            "--dev-repo".to_string(),
            String::new(),
        ];
        let cleared = LaunchConfig::from_env_and_args_with(
            |key| (key == "PI_POCKET_REPO").then(|| "/env/pi-pocket".to_string()),
            &clear_args,
        );
        assert_eq!(cleared.repo_dir, None);

        // Dangling --dev-repo without a value stays None
        let dangling_args = vec!["pi-pocket-desktop".to_string(), "--dev-repo".to_string()];
        let dangling = LaunchConfig::from_env_and_args_with(no_env, &dangling_args);
        assert_eq!(dangling.repo_dir, None);
    }
}
