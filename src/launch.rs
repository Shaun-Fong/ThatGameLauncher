use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::config::{Config, GAME_EXE_NAME};
use crate::util;

/// The tuning variables Play.cmd sets before launching victory. Keeping them in
/// one place makes the launcher behave like the reference script.
const PROFILE_ENV: &[(&str, &str)] = &[
    ("VICTORY_LOG", "info"),
    ("VICTORY_TEXTURE_NO_WAIT", "1"),
    ("VICTORY_WIDE_BACK", "1"),
    ("VICTORY_CARD_REHASH_RUNS", "1"),
    ("VICTORY_JOIN_COPIES", "1"),
    ("VICTORY_RELAY_COPY", "1"),
    ("VICTORY_MAP_THREADS", "1"),
    ("VICTORY_TITLE_PRIORITIES", "0"),
    ("VICTORY_CARD_AWAKE", "1"),
    ("VICTORY_SHOW_AFTER", "1"),
    ("VICTORY_AMBIENT", "0.8"),
    ("VICTORY_D3D12_DRED", "light"),
    ("VICTORY_SKIP_PIPELINES", "none"),
    ("VICTORY_UNDER_WIDE", "0"),
    ("VICTORY_LAND_ECHO", "0"),
    ("VICTORY_LATE_WAIT_LISTS", "32"),
    ("VICTORY_RELAY", "1"),
    ("VICTORY_CARD_STEPS", "0"),
    ("VICTORY_STALL_HOLD", "1"),
    ("VICTORY_TABLES_AT_LANDING", "1"),
    ("VICTORY_PAGE_WRITES", "1"),
    ("VICTORY_REFLECTION", "miss"),
    ("VICTORY_AMBIENT_MIN", "0.08"),
    ("VICTORY_TABLE_LAYOUTS", "0"),
    ("VICTORY_SHARED_READS", "0"),
];

pub struct StartedGame {
    pub child: Child,
    pub log_path: PathBuf,
    pub command_line: String,
    pub warnings: Vec<String>,
}

pub fn start(cfg: &Config) -> Result<StartedGame, String> {
    let victory = cfg.victory_exe_path();
    let game_dir = cfg.game_dir_path();
    let game_exe = game_dir.join(GAME_EXE_NAME);
    let data_dir = cfg.data_dir_path();
    let cache_dir = cfg.cache_dir_path();

    let victory_meta = std::fs::metadata(&victory)
        .map_err(|e| format!("victory.exe 不可用：{}（{}）", victory.display(), e))?;
    if !victory_meta.is_file() {
        return Err(format!("victory.exe 不是文件：{}", victory.display()));
    }
    if !game_exe.is_file() {
        return Err(format!("游戏主程序不存在：{}", game_exe.display()));
    }
    for (label, path) in [("数据目录", &data_dir), ("缓存目录", &cache_dir)] {
        if crate::config::path_is_within(path, &game_dir) {
            return Err(format!(
                "{label}不能位于游戏目录内：{}。请改到游戏目录之外。",
                path.display()
            ));
        }
    }

    std::fs::create_dir_all(&data_dir)
        .map_err(|e| format!("创建数据目录失败：{}（{}）", data_dir.display(), e))?;
    std::fs::create_dir_all(&cache_dir)
        .map_err(|e| format!("创建缓存目录失败：{}（{}）", cache_dir.display(), e))?;
    let logs_dir = crate::config::logs_dir();
    std::fs::create_dir_all(&logs_dir)
        .map_err(|e| format!("创建日志目录失败：{}（{}）", logs_dir.display(), e))?;

    let mut warnings = Vec::new();
    let victory_dir = victory
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    if !victory_dir.join("D3D12").join("D3D12Core.dll").is_file() {
        warnings.push(format!(
            "未找到 {}，若游戏无法启动请检查 D3D12 文件。",
            victory_dir.join("D3D12").join("D3D12Core.dll").display()
        ));
    }

    let log_path = logs_dir.join(format!("victory-{}.log", util::file_timestamp()));
    let mut log = std::fs::File::create(&log_path)
        .map_err(|e| format!("创建 victory 日志失败：{}（{}）", log_path.display(), e))?;

    let mut cmd = Command::new(&victory);
    cmd.current_dir(&victory_dir);
    cmd.arg("run");
    cmd.arg(&game_exe);
    cmd.arg("--execute");
    if cfg.console_series_s {
        cmd.arg("--console");
        cmd.arg("series-s");
    }

    for (key, _) in std::env::vars_os() {
        let Some(key) = key.to_str() else {
            continue;
        };
        if key.to_ascii_uppercase().starts_with("VICTORY_") {
            cmd.env_remove(key);
        }
    }
    for (key, value) in PROFILE_ENV {
        cmd.env(key, value);
    }
    cmd.env("VICTORY_GAME_DIR", &game_dir);
    cmd.env("VICTORY_DATA_DIR", &data_dir);
    cmd.env("VICTORY_CACHE_DIR", &cache_dir);
    cmd.stdout(Stdio::from(
        log.try_clone()
            .map_err(|e| format!("复制日志句柄失败：{}", e))?,
    ));
    cmd.stderr(Stdio::from(
        log.try_clone()
            .map_err(|e| format!("复制日志句柄失败：{}", e))?,
    ));

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let command_line = command_preview(&cmd);
    let _ = writeln!(log, "# ThatGameLauncher victory log");
    let _ = writeln!(log, "# started={}", util::pretty_timestamp());
    let _ = writeln!(log, "# exe={}", victory.display());
    let _ = writeln!(log, "# workdir={}", victory_dir.display());
    let _ = writeln!(log, "# command={command_line}");
    let _ = writeln!(log, "# game_dir={}", game_dir.display());
    let _ = writeln!(log, "# data_dir={}", data_dir.display());
    let _ = writeln!(log, "# cache_dir={}", cache_dir.display());
    for (key, value) in PROFILE_ENV {
        let _ = writeln!(log, "# env {key}={value}");
    }
    let _ = writeln!(log, "# env VICTORY_GAME_DIR={}", game_dir.display());
    let _ = writeln!(log, "# env VICTORY_DATA_DIR={}", data_dir.display());
    let _ = writeln!(log, "# env VICTORY_CACHE_DIR={}", cache_dir.display());
    let _ = writeln!(log, "# ---- victory output ----");
    let _ = log.flush();

    let child = cmd
        .spawn()
        .map_err(|e| format!("启动 victory.exe 失败：{}（{}）", victory.display(), e))?;

    Ok(StartedGame {
        child,
        log_path,
        command_line,
        warnings,
    })
}

pub fn append_log(path: &Path, line: &str) {
    if let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(path) {
        let _ = writeln!(file, "\r\n# [{}] {}", util::log_time(), line);
    }
}

fn command_preview(cmd: &Command) -> String {
    let mut out = quote(cmd.get_program());
    for arg in cmd.get_args() {
        out.push(' ');
        out.push_str(&quote(arg));
    }
    out
}

fn quote(value: &OsStr) -> String {
    let text = value.to_string_lossy();
    if text.contains(' ') || text.contains('\t') || text.contains('"') {
        format!("\"{}\"", text.replace('"', "\\\""))
    } else {
        text.into_owned()
    }
}
