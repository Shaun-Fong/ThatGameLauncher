use std::collections::HashSet;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

use crate::util;

const BASELINE_HEADER: &str = "# ThatGameLauncher baseline v1";
const PARTIAL_HEADER: &str = "# ThatGameLauncher partial v1";
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Path relative to the game directory, using backslashes and the original case.
    pub rel: String,
    pub size: u64,
    /// Windows FILETIME (100 ns ticks since 1601-01-01), exact value from metadata.
    pub mtime: u64,
    /// Lower-case SHA-256 hex; empty while a scan has not hashed the file yet.
    pub sha256: String,
}

impl Entry {
    pub fn key(&self) -> String {
        normalize_key(&self.rel)
    }
}

pub fn normalize_key(rel: &str) -> String {
    rel.replace('/', "\\").to_lowercase()
}

/// Torrent sidecar files are not part of the game payload. They are skipped by
/// scanning and also filtered out of existing baselines, so adding or removing
/// a `.torrent` file never changes the verification result.
fn is_ignored_name(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".torrent")
}

fn is_ignored_rel(rel: &str) -> bool {
    rel.rsplit(|c| c == '\\' || c == '/')
        .next()
        .map(is_ignored_name)
        .unwrap_or(false)
}

#[derive(Default)]
pub struct Scan {
    pub entries: Vec<Entry>,
    pub warnings: Vec<String>,
}

/// Recursively list every regular file under `root`. Symlinks and other reparse
/// points are skipped so a junction cannot pull unrelated data into the baseline.
pub fn scan_game_dir(root: &Path) -> Result<Scan, String> {
    let metadata = std::fs::metadata(root)
        .map_err(|e| format!("无法读取游戏目录：{}（{}）", root.display(), e))?;
    if !metadata.is_dir() {
        return Err(format!("游戏目录不是文件夹：{}", root.display()));
    }

    let mut scan = Scan::default();
    walk(root, root, &mut scan.entries, &mut scan.warnings)?;
    scan.entries.sort_by_key(Entry::key);
    Ok(scan)
}

fn walk(
    root: &Path,
    dir: &Path,
    entries: &mut Vec<Entry>,
    warnings: &mut Vec<String>,
) -> Result<(), String> {
    let read_dir = std::fs::read_dir(dir)
        .map_err(|e| format!("无法读取文件夹：{}（{}）", dir.display(), e))?;

    for item in read_dir {
        let item = match item {
            Ok(item) => item,
            Err(err) => {
                warnings.push(format!("读取目录项失败：{}（{}）", dir.display(), err));
                continue;
            }
        };
        let path = item.path();
        if let Some(name) = path.file_name() {
            if is_ignored_name(&name.to_string_lossy()) {
                continue;
            }
        }
        // Use symlink_metadata: DirEntry::metadata follows reparse points, which
        // would let a junction pull files from outside the game directory into
        // the baseline. symlink_metadata reports the reparse attribute itself.
        let metadata = match std::fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(err) => {
                warnings.push(format!("读取文件信息失败：{}（{}）", path.display(), err));
                continue;
            }
        };
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            continue;
        }
        let file_type = metadata.file_type();

        if file_type.is_dir() {
            if let Err(err) = walk(root, &path, entries, warnings) {
                warnings.push(err);
            }
        } else if file_type.is_file() {
            let Ok(rel) = path.strip_prefix(root) else {
                warnings.push(format!("无法计算相对路径：{}", path.display()));
                continue;
            };
            if rel.as_os_str().is_empty() {
                continue;
            }
            entries.push(Entry {
                rel: rel.to_string_lossy().replace('/', "\\"),
                size: metadata.len(),
                mtime: metadata.last_write_time(),
                sha256: String::new(),
            });
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Baseline {
    pub created: String,
    pub game_dir: String,
    pub entries: Vec<Entry>,
}

pub struct Partial {
    pub game_dir: String,
    pub entries: Vec<Entry>,
}

pub fn baseline_path() -> PathBuf {
    crate::config::baseline_path()
}

pub fn partial_path() -> PathBuf {
    crate::config::partial_path()
}

const EMBEDDED_BASELINE_TEXT: &str = include_str!("../baseline_embedded.txt");

/// Baseline shipped inside the executable. It describes the game files that
/// were present when this build was made. A local baseline.sha256, if the user
/// rebuilds one, takes precedence over it.
pub fn embedded_baseline() -> Result<Baseline, String> {
    parse_baseline(EMBEDDED_BASELINE_TEXT).map_err(|err| format!("内置基线无效：{err}"))
}

pub fn read_baseline() -> Result<Option<Baseline>, String> {
    read_baseline_from(&baseline_path())
}

pub fn read_baseline_from(path: &Path) -> Result<Option<Baseline>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("读取基线失败：{}（{}）", path.display(), err)),
    };
    parse_baseline(&text).map(Some)
}

fn parse_baseline(text: &str) -> Result<Baseline, String> {
    let parsed = parse_manifest(text, BASELINE_HEADER, false)?;
    Ok(Baseline {
        created: parsed.created,
        game_dir: parsed.game_dir,
        entries: parsed.entries,
    })
}

fn parse_manifest(
    text: &str,
    expected_header: &str,
    allow_empty: bool,
) -> Result<Baseline, String> {
    let mut lines = text.trim_start_matches('\u{feff}').lines().enumerate();
    let mut saw_header = false;
    let mut created = String::new();
    let mut game_dir = String::new();
    let mut entries = Vec::new();
    let mut seen = HashSet::new();

    for (index, raw) in lines.by_ref() {
        let line = raw.trim_end_matches('\r');
        if !saw_header {
            if line.trim().is_empty() {
                continue;
            }
            if line != expected_header {
                return Err(format!(
                    "基线文件头不正确（第 {} 行）：应为“{}”",
                    index + 1,
                    expected_header
                ));
            }
            saw_header = true;
            continue;
        }

        if line.is_empty() {
            continue;
        }
        if let Some(comment) = line.strip_prefix('#') {
            if let Some(value) = comment.trim().strip_prefix("created=") {
                created = value.to_string();
            } else if let Some(value) = comment.trim().strip_prefix("game_dir=") {
                game_dir = value.to_string();
            }
            continue;
        }

        let parts: Vec<&str> = line.splitn(4, '\t').collect();
        if parts.len() != 4 {
            return Err(format!("基线第 {} 行格式不正确", index + 1));
        }
        let sha256 = parts[0].trim().to_ascii_lowercase();
        if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("基线第 {} 行的 SHA-256 无效", index + 1));
        }
        let size = parts[1]
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("基线第 {} 行的文件大小无效", index + 1))?;
        let mtime = parts[2]
            .trim()
            .parse::<u64>()
            .map_err(|_| format!("基线第 {} 行的修改时间无效", index + 1))?;
        let rel = parts[3].to_string();
        if is_ignored_rel(&rel) {
            continue;
        }
        if let Err(err) = validate_rel(&rel) {
            return Err(format!("基线第 {} 行：{err}", index + 1));
        }
        let entry = Entry {
            rel,
            size,
            mtime,
            sha256,
        };
        if !seen.insert(entry.key()) {
            return Err(format!("基线第 {} 行重复：{}", index + 1, entry.rel));
        }
        entries.push(entry);
    }

    if !saw_header {
        return Err("基线文件为空".to_string());
    }
    if entries.is_empty() && !allow_empty {
        return Err("基线文件不包含任何文件记录".to_string());
    }
    Ok(Baseline {
        created,
        game_dir,
        entries,
    })
}

pub fn baseline_text(root: &Path, entries: &[Entry]) -> Result<String, String> {
    let mut sorted: Vec<&Entry> = entries
        .iter()
        .filter(|entry| !is_ignored_rel(&entry.rel))
        .collect();
    sorted.sort_by_key(|entry| entry.key());

    let mut out = String::new();
    out.push_str(BASELINE_HEADER);
    out.push('\n');
    out.push_str(&format!("# created={}\n", util::pretty_timestamp()));
    out.push_str(&format!("# game_dir={}\n", root.display()));
    for entry in sorted {
        validate_entry(entry)?;
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            entry.sha256.to_ascii_lowercase(),
            entry.size,
            entry.mtime,
            entry.rel
        ));
    }
    Ok(out)
}

fn validate_rel(rel: &str) -> Result<(), String> {
    if rel.is_empty() {
        return Err("文件名为空".to_string());
    }
    if rel.contains('\t') || rel.contains('\n') || rel.contains('\r') || rel.contains(':') {
        return Err(format!("文件名包含非法字符：{rel}"));
    }
    let path = Path::new(rel);
    if path.is_absolute() {
        return Err(format!("文件名不能是绝对路径：{rel}"));
    }
    if path
        .components()
        .any(|component| !matches!(component, std::path::Component::Normal(_)))
    {
        return Err(format!("文件名包含非法路径组件：{rel}"));
    }
    Ok(())
}

fn validate_entry(entry: &Entry) -> Result<(), String> {
    if entry.sha256.len() != 64 || !entry.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("文件缺少有效的 SHA-256：{}", entry.rel));
    }
    validate_rel(&entry.rel)
}

pub fn write_baseline_to(path: &Path, root: &Path, entries: &[Entry]) -> Result<(), String> {
    let text = baseline_text(root, entries)?;
    util::atomic_write(path, text.as_bytes())
}

pub fn write_baseline(root: &Path, entries: &[Entry]) -> Result<(), String> {
    write_baseline_to(&baseline_path(), root, entries)?;
    clear_partial();
    Ok(())
}

pub fn read_partial() -> Result<Option<Partial>, String> {
    let path = partial_path();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("读取未完成基线失败：{}（{}）", path.display(), err)),
    };
    let parsed = parse_manifest(&text, PARTIAL_HEADER, true)?;
    Ok(Some(Partial {
        game_dir: parsed.game_dir,
        entries: parsed.entries,
    }))
}

pub fn write_partial(root: &Path, entries: &[Entry]) -> Result<(), String> {
    let mut sorted: Vec<&Entry> = entries
        .iter()
        .filter(|entry| !is_ignored_rel(&entry.rel))
        .collect();
    sorted.sort_by_key(|entry| entry.key());

    let mut out = String::new();
    out.push_str(PARTIAL_HEADER);
    out.push('\n');
    out.push_str(&format!("# created={}\n", util::pretty_timestamp()));
    out.push_str(&format!("# game_dir={}\n", root.display()));
    for entry in sorted {
        validate_entry(entry)?;
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            entry.sha256.to_ascii_lowercase(),
            entry.size,
            entry.mtime,
            entry.rel
        ));
    }
    util::atomic_write(&partial_path(), out.as_bytes())
}

pub fn clear_partial() {
    let _ = std::fs::remove_file(partial_path());
}

pub fn partial_matches_root(partial: &Partial, root: &Path) -> bool {
    !partial.game_dir.trim().is_empty() && same_root(&partial.game_dir, root)
}

pub fn same_root(stored: &str, root: &Path) -> bool {
    let a = stored
        .trim_end_matches(|c| c == '\\' || c == '/')
        .replace('/', "\\")
        .to_lowercase();
    let b = root
        .to_string_lossy()
        .trim_end_matches(|c| c == '\\' || c == '/')
        .replace('/', "\\")
        .to_lowercase();
    a == b
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "tgl-manifest-{}-{}-{}",
            name,
            std::process::id(),
            nonce
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn scan_finds_nested_files() {
        let dir = temp_dir("scan");
        std::fs::write(dir.join("a.txt"), b"abc").unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("b.bin"), b"").unwrap();

        let scan = scan_game_dir(&dir).unwrap();
        assert_eq!(scan.entries.len(), 2);
        assert!(scan.warnings.is_empty());
        let a = scan.entries.iter().find(|e| e.rel == "a.txt").unwrap();
        assert_eq!(a.size, 3);
        let b = scan.entries.iter().find(|e| e.rel == "sub\\b.bin").unwrap();
        assert_eq!(b.size, 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_ignores_torrent_files() {
        let dir = temp_dir("torrent-scan");
        std::fs::write(dir.join("a.txt"), b"abc").unwrap();
        std::fs::write(dir.join("sidecar.torrent"), b"not part of the game").unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub").join("keep.bin"), b"keep").unwrap();
        std::fs::write(dir.join("sub").join("other.TORRENT"), b"ignored").unwrap();

        let scan = scan_game_dir(&dir).unwrap();
        let rels: Vec<&str> = scan
            .entries
            .iter()
            .map(|entry| entry.rel.as_str())
            .collect();
        assert_eq!(rels, vec!["a.txt", "sub\\keep.bin"]);
        assert!(is_ignored_rel(r"sub\other.TORRENT"));
        assert!(is_ignored_rel("sidecar.torrent"));
        assert!(!is_ignored_rel("sidecar.torrent.bak"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn baseline_ignores_torrent_entries() {
        let dir = temp_dir("torrent-baseline");
        let file = dir.join("baseline.sha256");
        let entries = vec![
            Entry {
                rel: "a.txt".into(),
                size: 1,
                mtime: 7,
                sha256: "a".repeat(64),
            },
            Entry {
                rel: "sidecar.torrent".into(),
                size: 2,
                mtime: 8,
                sha256: "b".repeat(64),
            },
        ];
        write_baseline_to(&file, Path::new("D:\\Game"), &entries).unwrap();
        let parsed = read_baseline_from(&file).unwrap().unwrap();
        assert_eq!(parsed.entries.len(), 1);
        assert_eq!(parsed.entries[0].rel, "a.txt");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn baseline_roundtrip_and_replace() {
        let dir = temp_dir("baseline");
        let file = dir.join("baseline.sha256");
        let entries = vec![
            Entry {
                rel: "b.txt".into(),
                size: 2,
                mtime: 42,
                sha256: "b".repeat(64),
            },
            Entry {
                rel: "a.txt".into(),
                size: 1,
                mtime: 7,
                sha256: "a".repeat(64),
            },
        ];
        write_baseline_to(&file, Path::new("D:\\Game"), &entries).unwrap();
        let first = read_baseline_from(&file).unwrap().unwrap();
        assert_eq!(first.entries.len(), 2);
        assert_eq!(first.entries[0].rel, "a.txt");
        assert_eq!(first.entries[1].rel, "b.txt");
        assert_eq!(first.game_dir, "D:\\Game");

        // Writing again must replace the existing file, not fail.
        write_baseline_to(&file, Path::new("D:\\Game"), &entries).unwrap();
        let second = read_baseline_from(&file).unwrap().unwrap();
        assert_eq!(second.entries, first.entries);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_baseline_is_none() {
        let dir = temp_dir("missing");
        let file = dir.join("nope.sha256");
        assert!(read_baseline_from(&file).unwrap().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_baseline_is_rejected() {
        let dir = temp_dir("invalid");
        let file = dir.join("bad.sha256");
        std::fs::write(&file, "# wrong header\n").unwrap();
        assert!(read_baseline_from(&file).is_err());
        std::fs::write(
            &file,
            format!("{BASELINE_HEADER}\n# created=x\nnot-a-hash\t1\t2\ta.txt\n"),
        )
        .unwrap();
        assert!(read_baseline_from(&file).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn traversal_relative_paths_are_rejected() {
        for rel in [
            r"..\evil.exe",
            r"data\..\..\evil.exe",
            r"C:\evil.exe",
            r"\\server\share\evil.exe",
            "data:stream",
            "",
        ] {
            assert!(validate_rel(rel).is_err(), "accepted {rel:?}");
        }
        assert!(validate_rel(r"data\sub\a.bin").is_ok());
    }

    #[test]
    fn key_normalizes_case_and_separators() {
        assert_eq!(normalize_key("Data\\Pack\\A.RPF"), "data\\pack\\a.rpf");
        assert_eq!(normalize_key("data/pack/a.rpf"), "data\\pack\\a.rpf");
    }
}
