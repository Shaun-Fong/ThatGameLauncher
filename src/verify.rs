use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::config::{Config, VerifyMode, GAME_EXE_NAME};
use crate::hash::{self, HashError};
use crate::manifest::{self, Entry};
use crate::util;

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle = 0,
    Scanning = 1,
    Checking = 2,
    Hashing = 3,
    Building = 4,
    Done = 5,
}

impl Phase {
    pub fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Scanning,
            2 => Self::Checking,
            3 => Self::Hashing,
            4 => Self::Building,
            5 => Self::Done,
            _ => Self::Idle,
        }
    }
}

pub struct Progress {
    pub cancel: AtomicBool,
    pub phase: AtomicU8,
    pub files_done: AtomicU64,
    pub files_total: AtomicU64,
    pub bytes_done: AtomicU64,
    pub bytes_total: AtomicU64,
    current: Mutex<String>,
}

#[derive(Clone, Debug)]
pub struct ProgressSnapshot {
    pub phase: Phase,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub current: String,
}

impl Progress {
    pub fn new() -> Self {
        Self {
            cancel: AtomicBool::new(false),
            phase: AtomicU8::new(Phase::Idle as u8),
            files_done: AtomicU64::new(0),
            files_total: AtomicU64::new(0),
            bytes_done: AtomicU64::new(0),
            bytes_total: AtomicU64::new(0),
            current: Mutex::new(String::new()),
        }
    }

    pub fn reset(&self) {
        self.cancel.store(false, Ordering::Relaxed);
        self.phase.store(Phase::Idle as u8, Ordering::Relaxed);
        self.files_done.store(0, Ordering::Relaxed);
        self.files_total.store(0, Ordering::Relaxed);
        self.bytes_done.store(0, Ordering::Relaxed);
        self.bytes_total.store(0, Ordering::Relaxed);
        self.set_current("");
    }

    pub fn set_phase(&self, phase: Phase) {
        self.phase.store(phase as u8, Ordering::Relaxed);
    }

    pub fn set_totals(&self, files: u64, bytes: u64) {
        self.files_total.store(files, Ordering::Relaxed);
        self.bytes_total.store(bytes, Ordering::Relaxed);
    }

    pub fn set_current(&self, text: &str) {
        if let Ok(mut current) = self.current.lock() {
            *current = text.to_string();
        }
    }

    pub fn request_cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn snapshot(&self) -> ProgressSnapshot {
        ProgressSnapshot {
            phase: Phase::from_u8(self.phase.load(Ordering::Relaxed)),
            files_done: self.files_done.load(Ordering::Relaxed),
            files_total: self.files_total.load(Ordering::Relaxed),
            bytes_done: self.bytes_done.load(Ordering::Relaxed),
            bytes_total: self.bytes_total.load(Ordering::Relaxed),
            current: self.current.lock().map(|s| s.clone()).unwrap_or_default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IssueKind {
    Missing,
    Changed,
    New,
    Unreadable,
}

impl IssueKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Missing => "缺失",
            Self::Changed => "内容不同",
            Self::New => "多余文件",
            Self::Unreadable => "无法读取",
        }
    }

    fn order(self) -> u8 {
        match self {
            Self::Missing => 0,
            Self::Changed => 1,
            Self::New => 2,
            Self::Unreadable => 3,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Issue {
    pub kind: IssueKind,
    pub rel: String,
    pub detail: String,
}

#[derive(Clone, Debug)]
pub struct VerifyReport {
    pub mode: VerifyMode,
    pub game_dir: PathBuf,
    pub baseline_created: String,
    pub baseline_embedded: bool,
    pub total_files: u64,
    pub total_bytes: u64,
    pub quick_matched: u64,
    pub hashed_files: u64,
    pub metadata_only: u64,
    pub issues: Vec<Issue>,
    pub warnings: Vec<String>,
    pub elapsed: Duration,
    pub cancelled: bool,
}

impl VerifyReport {
    pub fn ok(&self) -> bool {
        !self.cancelled && self.issues.is_empty()
    }

    pub fn issue_count(&self, kind: IssueKind) -> usize {
        self.issues.iter().filter(|i| i.kind == kind).count()
    }

    pub fn text(&self, issue_limit: usize) -> String {
        let mut out = String::new();
        let status = if self.cancelled {
            "已取消"
        } else if self.issues.is_empty() {
            "通过"
        } else {
            "失败"
        };
        let _ = writeln!(out, "游戏文件校验报告（{status}）");
        let _ = writeln!(out, "生成时间：{}", util::pretty_timestamp());
        let _ = writeln!(out, "游戏目录：{}", self.game_dir.display());
        let _ = writeln!(out, "校验模式：{}", self.mode.label());
        if self.baseline_embedded {
            let _ = writeln!(out, "基线来源：内置（随程序发布）");
        }
        if !self.baseline_created.is_empty() {
            let _ = writeln!(out, "基线建立：{}", self.baseline_created);
        }
        let _ = writeln!(
            out,
            "文件数量：{} 个，合计 {}",
            self.total_files,
            util::format_bytes(self.total_bytes)
        );
        let _ = writeln!(
            out,
            "快速通过：{}，SHA-256 校验：{}，仅时间不同：{}",
            self.quick_matched, self.hashed_files, self.metadata_only
        );
        let _ = writeln!(
            out,
            "问题：缺失 {}，内容不同 {}，多余文件 {}，无法读取 {}",
            self.issue_count(IssueKind::Missing),
            self.issue_count(IssueKind::Changed),
            self.issue_count(IssueKind::New),
            self.issue_count(IssueKind::Unreadable)
        );
        let _ = writeln!(out, "耗时：{}", util::format_duration(self.elapsed));

        if !self.warnings.is_empty() {
            let _ = writeln!(out, "\r\n注意：");
            for warning in &self.warnings {
                let _ = writeln!(out, "- {warning}");
            }
        }

        if !self.issues.is_empty() {
            let shown = issue_limit.min(self.issues.len());
            let _ = writeln!(out, "\r\n问题明细：");
            for (index, issue) in self.issues.iter().take(shown).enumerate() {
                let _ = writeln!(out, "{}. [{}] {}", index + 1, issue.kind.label(), issue.rel);
                if !issue.detail.is_empty() {
                    for line in issue.detail.lines() {
                        let _ = writeln!(out, "   {line}");
                    }
                }
            }
            if shown < self.issues.len() {
                let _ = writeln!(out, "……其余 {} 项已写入日志。", self.issues.len() - shown);
            }
        }
        out
    }
}

#[derive(Clone, Debug)]
pub struct BuildReport {
    pub game_dir: PathBuf,
    pub total_files: u64,
    pub total_bytes: u64,
    pub resumed_files: u64,
    pub hashed_files: u64,
    pub warnings: Vec<String>,
    pub elapsed: Duration,
    pub cancelled: bool,
}

impl BuildReport {
    pub fn text(&self) -> String {
        let mut out = String::new();
        let status = if self.cancelled {
            "已取消"
        } else {
            "完成"
        };
        let _ = writeln!(out, "基线建立报告（{status}）");
        let _ = writeln!(out, "生成时间：{}", util::pretty_timestamp());
        let _ = writeln!(out, "游戏目录：{}", self.game_dir.display());
        let _ = writeln!(
            out,
            "文件数量：{} 个，合计 {}",
            self.total_files,
            util::format_bytes(self.total_bytes)
        );
        let _ = writeln!(
            out,
            "本次读取：{} 个；沿用上次进度：{} 个",
            self.hashed_files, self.resumed_files
        );
        let _ = writeln!(out, "耗时：{}", util::format_duration(self.elapsed));
        if self.cancelled {
            let _ = writeln!(out, "\r\n已保存断点，下次建立基线时会从已完成的位置继续。");
        }
        if !self.warnings.is_empty() {
            let _ = writeln!(out, "\r\n注意：");
            for warning in &self.warnings {
                let _ = writeln!(out, "- {warning}");
            }
        }
        out
    }
}

pub fn check_game_dir(path: &Path) -> Result<(), String> {
    let metadata = std::fs::metadata(path)
        .map_err(|e| format!("无法访问游戏目录：{}（{}）", path.display(), e))?;
    if !metadata.is_dir() {
        return Err(format!("游戏目录不是文件夹：{}", path.display()));
    }
    Ok(())
}

pub fn check_victory_exe(path: &Path) -> Result<(), String> {
    let metadata = std::fs::metadata(path)
        .map_err(|e| format!("无法访问 victory.exe：{}（{}）", path.display(), e))?;
    if !metadata.is_file() {
        return Err(format!("victory.exe 不是文件：{}", path.display()));
    }
    Ok(())
}

pub fn run_verify(cfg: &Config, progress: &Progress) -> Result<VerifyReport, String> {
    progress.reset();
    let started = Instant::now();
    let game_dir = cfg.game_dir_path();
    check_game_dir(&game_dir)?;

    progress.set_phase(Phase::Scanning);
    progress.set_current("正在扫描游戏目录…");
    let scan = manifest::scan_game_dir(&game_dir)?;
    let mut warnings = scan.warnings;

    let (baseline, baseline_embedded) = match manifest::read_baseline()? {
        Some(baseline) => (baseline, false),
        None => (manifest::embedded_baseline()?, true),
    };
    if !baseline.game_dir.trim().is_empty() && !manifest::same_root(&baseline.game_dir, &game_dir) {
        warnings.push(format!(
            "基线记录的目录是 {}，与当前游戏目录不同；相对路径相同的前提下仍会继续比对。",
            baseline.game_dir
        ));
    }

    let baseline_map: HashMap<String, Entry> = baseline
        .entries
        .into_iter()
        .map(|entry| (entry.key(), entry))
        .collect();
    let total_bytes: u64 = scan.entries.iter().map(|entry| entry.size).sum();
    progress.set_totals(scan.entries.len() as u64, 0);

    let mut issues: Vec<Issue> = Vec::new();
    let mut matched_keys: HashSet<String> = HashSet::new();
    let mut to_hash: Vec<usize> = Vec::new();
    let mut quick_matched = 0u64;
    let mut done = 0u64;
    let mut cancelled = false;

    progress.set_phase(Phase::Checking);
    for (index, entry) in scan.entries.iter().enumerate() {
        if progress.is_cancelled() {
            cancelled = true;
            break;
        }
        progress.set_current(&entry.rel);
        let key = entry.key();
        match baseline_map.get(&key) {
            Some(base) => {
                matched_keys.insert(key);
                if cfg.mode == VerifyMode::Quick
                    && base.size == entry.size
                    && base.mtime == entry.mtime
                {
                    quick_matched += 1;
                    done += 1;
                } else {
                    to_hash.push(index);
                }
            }
            None => {
                issues.push(Issue {
                    kind: IssueKind::New,
                    rel: entry.rel.clone(),
                    detail: "该文件不在基线中：游戏文件被新增或替换。".to_string(),
                });
                done += 1;
            }
        }
        progress.files_done.store(done, Ordering::Relaxed);
    }

    if !cancelled {
        for base in baseline_map.values() {
            if !matched_keys.contains(&base.key()) {
                issues.push(Issue {
                    kind: IssueKind::Missing,
                    rel: base.rel.clone(),
                    detail: "基线中存在该文件，但游戏目录中找不到。".to_string(),
                });
            }
        }

        let game_exe = cfg.game_exe_path();
        if !game_exe.is_file()
            && !issues
                .iter()
                .any(|issue| manifest::normalize_key(&issue.rel) == GAME_EXE_NAME)
        {
            issues.push(Issue {
                kind: IssueKind::Missing,
                rel: GAME_EXE_NAME.to_string(),
                detail: format!("游戏主程序不存在：{}", game_exe.display()),
            });
        }
    }

    let hash_bytes_total: u64 = to_hash.iter().map(|&index| scan.entries[index].size).sum();
    progress.set_totals(scan.entries.len() as u64, hash_bytes_total);

    let mut hashed_files = 0u64;
    if !cancelled {
        progress.set_phase(Phase::Hashing);
        for &index in &to_hash {
            if progress.is_cancelled() {
                cancelled = true;
                break;
            }
            let entry = &scan.entries[index];
            progress.set_current(&entry.rel);
            let expected = baseline_map
                .get(&entry.key())
                .map(|base| base.sha256.clone())
                .unwrap_or_default();
            let path = game_dir.join(&entry.rel);
            match hash::hash_file(&path, &progress.bytes_done, &progress.cancel) {
                Ok(actual) => {
                    hashed_files += 1;
                    if actual != expected {
                        issues.push(Issue {
                            kind: IssueKind::Changed,
                            rel: entry.rel.clone(),
                            detail: format!(
                                "SHA-256 与基线不一致。\n期望：{expected}\n实际：{actual}"
                            ),
                        });
                    }
                }
                Err(HashError::Cancelled) => {
                    cancelled = true;
                    break;
                }
                Err(err) => {
                    issues.push(Issue {
                        kind: IssueKind::Unreadable,
                        rel: entry.rel.clone(),
                        detail: err.to_string(),
                    });
                }
            }
        }
    }

    let metadata_only = if cfg.mode == VerifyMode::Quick {
        hashed_files.saturating_sub(
            issues
                .iter()
                .filter(|issue| issue.kind == IssueKind::Changed)
                .count() as u64,
        )
    } else {
        0
    };
    if metadata_only > 0 {
        warnings.push(format!(
            "{metadata_only} 个文件的大小或修改时间与基线不同，但 SHA-256 内容一致。"
        ));
    }

    issues.sort_by(|a, b| {
        a.kind
            .order()
            .cmp(&b.kind.order())
            .then_with(|| a.rel.to_lowercase().cmp(&b.rel.to_lowercase()))
    });

    progress.set_phase(Phase::Done);
    progress.set_current(if cancelled { "已取消" } else { "完成" });

    Ok(VerifyReport {
        mode: cfg.mode,
        game_dir,
        baseline_created: baseline.created,
        baseline_embedded,
        total_files: scan.entries.len() as u64,
        total_bytes,
        quick_matched,
        hashed_files,
        metadata_only,
        issues,
        warnings,
        elapsed: started.elapsed(),
        cancelled,
    })
}

pub fn build_baseline(game_dir: &Path, progress: &Progress) -> Result<BuildReport, String> {
    progress.reset();
    let started = Instant::now();
    check_game_dir(game_dir)?;

    progress.set_phase(Phase::Scanning);
    progress.set_current("正在扫描游戏目录…");
    let scan = manifest::scan_game_dir(game_dir)?;
    if scan.entries.is_empty() {
        return Err("游戏目录中没有文件，无法建立基线。".to_string());
    }
    let mut warnings = scan.warnings;
    let mut entries = scan.entries;
    let total_bytes: u64 = entries.iter().map(|entry| entry.size).sum();

    let mut resumed_map: HashMap<String, Entry> = HashMap::new();
    match manifest::read_partial() {
        Ok(Some(partial)) => {
            if manifest::partial_matches_root(&partial, game_dir) {
                resumed_map = partial
                    .entries
                    .into_iter()
                    .map(|entry| (entry.key(), entry))
                    .collect();
            } else if !partial.game_dir.trim().is_empty() {
                warnings
                    .push("发现另一游戏目录留下的未完成基线，已忽略；本次会重新建立。".to_string());
            }
        }
        Ok(None) => {}
        Err(err) => warnings.push(format!("未完成基线无法读取，已忽略：{err}")),
    }

    let mut resumed_files = 0u64;
    let mut resumed_bytes = 0u64;
    for entry in &mut entries {
        if let Some(part) = resumed_map.get(&entry.key()) {
            if part.size == entry.size
                && part.mtime == entry.mtime
                && part.sha256.len() == 64
                && part.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            {
                entry.sha256 = part.sha256.clone();
                resumed_files += 1;
                resumed_bytes += entry.size;
            }
        }
    }

    progress.set_phase(Phase::Building);
    progress.set_totals(entries.len() as u64, total_bytes);
    progress.files_done.store(resumed_files, Ordering::Relaxed);
    progress.bytes_done.store(resumed_bytes, Ordering::Relaxed);

    if !game_dir.join(GAME_EXE_NAME).is_file() {
        warnings.push(format!(
            "游戏主程序 {} 当前不存在；基线仍会建立，但启动前校验会报告缺失。",
            GAME_EXE_NAME
        ));
    }

    let mut hashed_files = 0u64;
    let mut cancelled = false;
    for index in 0..entries.len() {
        if progress.is_cancelled() {
            cancelled = true;
            break;
        }
        if !entries[index].sha256.is_empty() {
            continue;
        }
        let rel = entries[index].rel.clone();
        progress.set_current(&rel);
        let path = game_dir.join(&rel);
        match hash::hash_file(&path, &progress.bytes_done, &progress.cancel) {
            Ok(digest) => {
                entries[index].sha256 = digest;
                hashed_files += 1;
                progress
                    .files_done
                    .store(resumed_files + hashed_files, Ordering::Relaxed);
                let completed: Vec<Entry> = entries
                    .iter()
                    .filter(|entry| !entry.sha256.is_empty())
                    .cloned()
                    .collect();
                manifest::write_partial(game_dir, &completed)?;
            }
            Err(HashError::Cancelled) => {
                cancelled = true;
                break;
            }
            Err(err) => {
                let completed: Vec<Entry> = entries
                    .iter()
                    .filter(|entry| !entry.sha256.is_empty())
                    .cloned()
                    .collect();
                let _ = manifest::write_partial(game_dir, &completed);
                return Err(format!("建立基线时读取文件失败：{rel}（{err}）"));
            }
        }
    }

    let report = BuildReport {
        game_dir: game_dir.to_path_buf(),
        total_files: entries.len() as u64,
        total_bytes,
        resumed_files,
        hashed_files,
        warnings,
        elapsed: started.elapsed(),
        cancelled,
    };

    if cancelled {
        let completed: Vec<Entry> = entries
            .iter()
            .filter(|entry| !entry.sha256.is_empty())
            .cloned()
            .collect();
        manifest::write_partial(game_dir, &completed)?;
        progress.set_phase(Phase::Done);
        progress.set_current("已取消，断点已保存");
        return Ok(report);
    }

    manifest::write_baseline(game_dir, &entries)?;
    progress.set_phase(Phase::Done);
    progress.set_current("基线已建立");
    Ok(report)
}

fn write_log(prefix: &str, text: &str) -> Result<PathBuf, String> {
    let dir = crate::config::logs_dir();
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("创建日志目录失败：{}（{}）", dir.display(), e))?;
    let path = dir.join(format!("{prefix}-{}.log", util::file_timestamp()));
    std::fs::write(&path, text.as_bytes())
        .map_err(|e| format!("写入日志失败：{}（{}）", path.display(), e))?;
    Ok(path)
}

pub fn write_verify_log(report: &VerifyReport) -> Result<PathBuf, String> {
    write_log("verify", &report.text(usize::MAX))
}

pub fn write_build_log(report: &BuildReport) -> Result<PathBuf, String> {
    write_log("baseline", &report.text())
}
