use std::path::{Path, PathBuf};

use crate::params::{self, Param};

pub const APP_NAME: &str = "ThatGameLauncher";
pub const GAME_EXE_NAME: &str = "game_scarlett_master.exe";
pub const BASELINE_FILE: &str = "baseline.sha256";
pub const PARTIAL_FILE: &str = "baseline.partial";
pub const CONFIG_FILE: &str = "launcher.ini";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VerifyMode {
    /// Compare size + modification time for every file, and calculate SHA-256 only
    /// for files whose metadata differs. Game exe is covered by the same rule.
    Quick,
    /// Read every file and compare SHA-256.
    Full,
    /// Do not touch the game files at launch.
    Skip,
}

impl VerifyMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Quick => "quick",
            Self::Full => "full",
            Self::Skip => "skip",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Quick => "快速校验（大小 + 修改时间）",
            Self::Full => "完整校验（全部文件 SHA-256）",
            Self::Skip => "跳过校验（直接启动）",
        }
    }

    pub fn from_ini(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "full" | "sha256" | "完整" => Self::Full,
            "skip" | "none" | "off" | "跳过" => Self::Skip,
            _ => Self::Quick,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub game_dir: String,
    pub victory_exe: String,
    pub data_dir: String,
    pub cache_dir: String,
    pub mode: VerifyMode,
    pub console_series_s: bool,
    /// Environment variables sent to victory. Defaults to VICTORY_LOG only;
    /// users can add the Play.cmd tuning variables in the settings window.
    pub launch_params: Vec<Param>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            game_dir: String::new(),
            victory_exe: String::new(),
            data_dir: default_data_dir().to_string_lossy().into_owned(),
            cache_dir: default_cache_dir().to_string_lossy().into_owned(),
            mode: VerifyMode::Quick,
            console_series_s: false,
            launch_params: params::default_params(),
        }
    }
}

impl Config {
    pub fn load() -> Result<Self, String> {
        let path = config_path();
        let mut cfg = Self::default();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(cfg),
            Err(err) => return Err(format!("读取配置失败：{}（{}）", path.display(), err)),
        };

        for raw in text.trim_start_matches('\u{feff}').lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = unquote(value.trim());
            match key.trim().to_ascii_lowercase().as_str() {
                "game_dir" => cfg.game_dir = value,
                "victory_exe" => cfg.victory_exe = value,
                "data_dir" => {
                    if !value.trim().is_empty() {
                        cfg.data_dir = value
                    }
                }
                "cache_dir" => {
                    if !value.trim().is_empty() {
                        cfg.cache_dir = value
                    }
                }
                "verify_mode" => cfg.mode = VerifyMode::from_ini(&value),
                "console_series_s" => {
                    cfg.console_series_s = matches!(
                        value.to_ascii_lowercase().as_str(),
                        "1" | "true" | "yes" | "on"
                    )
                }
                "launch_params" => {
                    if let Ok(parsed) = params::parse_json(&value) {
                        cfg.launch_params = parsed;
                    }
                }
                _ => {}
            }
        }

        if cfg.data_dir.trim().is_empty() {
            cfg.data_dir = default_data_dir().to_string_lossy().into_owned();
        }
        if cfg.cache_dir.trim().is_empty() {
            cfg.cache_dir = default_cache_dir().to_string_lossy().into_owned();
        }
        Ok(cfg)
    }

    pub fn save(&self) -> Result<(), String> {
        let path = config_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("创建配置目录失败：{}（{}）", parent.display(), e))?;
        }
        let text = format!(
            "# {APP_NAME} 配置\n\
             # 路径均支持绝对路径；相对路径以启动器所在目录为基准。\n\
             game_dir={}\n\
             victory_exe={}\n\
             data_dir={}\n\
             cache_dir={}\n\
             verify_mode={}\n\
             console_series_s={}\n\
             launch_params={}\n",
            self.game_dir.trim(),
            self.victory_exe.trim(),
            self.data_dir.trim(),
            self.cache_dir.trim(),
            self.mode.as_str(),
            if self.console_series_s { 1 } else { 0 },
            params::to_json_compact(&self.launch_params),
        );
        crate::util::atomic_write(&path, text.as_bytes())
    }

    pub fn game_dir_path(&self) -> PathBuf {
        resolve_against_root(&self.game_dir)
    }

    pub fn victory_exe_path(&self) -> PathBuf {
        resolve_against_root(&self.victory_exe)
    }

    pub fn data_dir_path(&self) -> PathBuf {
        resolve_against_root(&self.data_dir)
    }

    pub fn cache_dir_path(&self) -> PathBuf {
        resolve_against_root(&self.cache_dir)
    }

    pub fn game_exe_path(&self) -> PathBuf {
        self.game_dir_path().join(GAME_EXE_NAME)
    }
}

pub fn app_root() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn config_path() -> PathBuf {
    app_root().join(CONFIG_FILE)
}

pub fn baseline_path() -> PathBuf {
    app_root().join(BASELINE_FILE)
}

pub fn partial_path() -> PathBuf {
    app_root().join(PARTIAL_FILE)
}

pub fn logs_dir() -> PathBuf {
    app_root().join("logs")
}

pub fn default_data_dir() -> PathBuf {
    app_root().join("data")
}

pub fn default_cache_dir() -> PathBuf {
    app_root().join("cache")
}

/// Resolve a user supplied path. Relative paths are anchored at the launcher
/// directory, so a portable copy keeps everything together.
pub fn resolve_against_root(input: &str) -> PathBuf {
    let trimmed = unquote(input.trim());
    let path = PathBuf::from(trimmed);
    if path.is_absolute() {
        path
    } else {
        app_root().join(path)
    }
}

/// Whether `child` is `parent` itself or lives below it. Paths are made
/// absolute first so `data` and `D:\launcher\data` compare the same way, and
/// components are compared case-insensitively as Windows does.
pub fn path_is_within(child: &Path, parent: &Path) -> bool {
    let child = std::path::absolute(child).unwrap_or_else(|_| child.to_path_buf());
    let parent = std::path::absolute(parent).unwrap_or_else(|_| parent.to_path_buf());
    let child = lexical_normalize(&child);
    let parent = lexical_normalize(&parent);
    let mut child_components = child.components();
    for parent_component in parent.components() {
        match child_components.next() {
            Some(child_component) if component_eq(&child_component, &parent_component) => {}
            _ => return false,
        }
    }
    true
}

/// Resolve `.` and `..` without touching the filesystem, so a not-yet-created
/// directory can still be compared with the game directory.
fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !out.pop() && !out.is_absolute() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn component_eq(a: &std::path::Component<'_>, b: &std::path::Component<'_>) -> bool {
    a.as_os_str()
        .to_string_lossy()
        .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
}

pub fn unquote(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.len() >= 2 {
        let bytes = trimmed.as_bytes();
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return trimmed[1..trimmed.len() - 1].trim().to_string();
        }
    }
    trimmed.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unquote_strips_pairs_only() {
        assert_eq!(unquote("  \"C:\\game\"  "), "C:\\game");
        assert_eq!(unquote("'C:\\game'"), "C:\\game");
        assert_eq!(unquote("\"C:\\game"), "\"C:\\game");
    }

    #[test]
    fn mode_roundtrip() {
        assert_eq!(VerifyMode::from_ini("full"), VerifyMode::Full);
        assert_eq!(VerifyMode::from_ini("quick"), VerifyMode::Quick);
        assert_eq!(VerifyMode::from_ini("skip"), VerifyMode::Skip);
        assert_eq!(VerifyMode::from_ini("anything"), VerifyMode::Quick);
    }

    #[test]
    fn path_containment_is_component_wise() {
        assert!(path_is_within(
            Path::new(r"D:\Game\cache"),
            Path::new(r"D:\Game")
        ));
        assert!(path_is_within(
            Path::new(r"d:\game\CACHE"),
            Path::new(r"D:\Game")
        ));
        assert!(path_is_within(Path::new(r"D:\Game"), Path::new(r"D:\Game")));
        assert!(!path_is_within(
            Path::new(r"D:\Game2\cache"),
            Path::new(r"D:\Game")
        ));
        assert!(!path_is_within(
            Path::new(r"D:\Game"),
            Path::new(r"D:\Game\cache")
        ));
        assert!(!path_is_within(
            Path::new(r"D:\Game\sub\..\..\Outside"),
            Path::new(r"D:\Game")
        ));
        assert!(path_is_within(
            Path::new(r"D:\Game\sub\..\cache"),
            Path::new(r"D:\Game")
        ));
    }
}
