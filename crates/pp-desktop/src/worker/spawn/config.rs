use std::path::PathBuf;

use pp_protocol::is_valid_access_mode;

#[derive(Debug, Clone)]
pub struct LaunchConfig {
    pub url: Option<String>,
    pub token: Option<String>,
    pub data_dir: Option<PathBuf>,
    pub repo_dir: PathBuf,
    pub auto_spawn: bool,
    pub access_mode: Option<String>,
    pub demo_scene: Option<String>,
}

impl LaunchConfig {
    pub fn from_env_and_args() -> Self {
        let mut url = std::env::var("PI_POCKET_URL").ok().filter(|s| !s.is_empty());
        let mut token = std::env::var("PI_POCKET_TOKEN")
            .ok()
            .filter(|s| !s.is_empty());
        let mut data_dir = std::env::var("PI_POCKET_DIR")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let mut access_mode = std::env::var("PI_POCKET_ACCESS")
            .ok()
            .filter(|s| is_valid_access_mode(s));
        let repo_dir = std::env::var("PI_POCKET_REPO")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/mnt/games/Development/pi-pocket"));
        let mut auto_spawn = true;
        let mut demo_scene = None;

        let args: Vec<String> = std::env::args().collect();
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
