//! Save-game import and backup.
//!
//! The game stores its profile under `<data>\7952987A`.  A backup is a ZIP
//! archive with that folder at its root.  Import accepts either such a ZIP or
//! an archive whose contents should be merged directly into the data folder.

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::config;

pub const SAVE_ID: &str = "7952987A";
const MAX_EXTRACT_BYTES: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportLayout {
    SaveFolder,
    DataRoot,
}

#[derive(Debug)]
pub struct ImportReport {
    pub archive: PathBuf,
    pub layout: ImportLayout,
    pub files: usize,
    pub bytes: u64,
    pub removed_existing: bool,
    pub warnings: Vec<String>,
}

impl ImportReport {
    pub fn text(&self) -> String {
        let layout = match self.layout {
            ImportLayout::SaveFolder => "压缩包内 7952987A 目录",
            ImportLayout::DataRoot => "压缩包根目录内容",
        };
        let mut text = format!(
            "存档已覆盖。\r\n\
             来源：{}\r\n\
             布局：{}\r\n\
             写入：{} 个文件，{}\r\n\
             {}",
            self.archive.display(),
            layout,
            self.files,
            crate::util::format_bytes(self.bytes),
            if self.removed_existing {
                "已删除原有 7952987A（以及数据目录下的 saves）后写入。"
            } else {
                "已合并到数据目录，未删除原有存档。"
            }
        );
        if !self.warnings.is_empty() {
            text.push_str("\r\n\r\n");
            text.push_str(&self.warnings.join("\r\n"));
        }
        text
    }
}

#[derive(Debug)]
pub struct BackupReport {
    pub path: PathBuf,
    pub files: usize,
    pub bytes: u64,
}

impl BackupReport {
    pub fn text(&self) -> String {
        format!(
            "存档已备份（仅包含 7952987A\\saves）。\r\n\
             文件：{}\r\n\
             内容：{} 个文件，{}\r\n\r\n\
             可以将这个压缩包放到安全的位置；需要时使用“覆盖存档”恢复。",
            self.path.display(),
            self.files,
            crate::util::format_bytes(self.bytes)
        )
    }
}

/// Import a ZIP into the configured data directory.
pub fn import_archive(data_dir: &Path, archive: &Path) -> Result<ImportReport, String> {
    if !archive.is_file() {
        return Err(format!("压缩包不存在：{}", archive.display()));
    }
    fs::create_dir_all(data_dir)
        .map_err(|err| format!("无法创建数据目录“{}”：{err}", data_dir.display()))?;

    let staging = Staging::new(data_dir)?;
    let extract_dir = staging.path().join("extract");
    fs::create_dir_all(&extract_dir).map_err(|err| format!("无法创建临时解压目录：{err}"))?;
    let (files, bytes) = extract_zip(archive, &extract_dir)?;

    let save_dir = find_save_folder(&extract_dir)?;
    let mut warnings = Vec::new();
    let removed_existing;
    let layout;

    if let Some(source) = save_dir {
        layout = ImportLayout::SaveFolder;
        let extras = count_other_entries(&extract_dir)?;
        if extras > 0 {
            warnings.push(format!(
                "压缩包内 7952987A 之外还有 {extras} 个顶层项目，已忽略。"
            ));
        }
        removed_existing = replace_save_folder(data_dir, &source, staging.path())?;
    } else {
        layout = ImportLayout::DataRoot;
        merge_children(&extract_dir, data_dir)?;
        removed_existing = false;
        warnings.push("压缩包内没有顶层 7952987A 目录，已把内容合并到数据目录。".to_string());
    }

    Ok(ImportReport {
        archive: archive.to_path_buf(),
        layout,
        files,
        bytes,
        removed_existing,
        warnings,
    })
}

/// ZIP `<data>\7952987A\saves` to `destination`, keeping the 7952987A wrapper.
pub fn backup_archive(data_dir: &Path, destination: &Path) -> Result<BackupReport, String> {
    let save_root = data_dir.join(SAVE_ID);
    let source = save_root.join("saves");
    let meta = fs::symlink_metadata(&source)
        .map_err(|_| format!("存档目录不存在：{}", source.display()))?;
    if !meta.is_dir() {
        return Err(format!("存档路径不是目录：{}", source.display()));
    }
    if config::path_is_within(destination, &save_root) {
        return Err("备份文件不能放在 7952987A 存档目录内。".to_string());
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| format!("无法创建备份目录“{}”：{err}", parent.display()))?;
    }

    let file_name = destination
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "7952987A.zip".to_string());
    let temp = destination.with_file_name(format!(".{file_name}.tmp-{}", unique_token()));
    let _guard = TempFile::new(temp.clone());

    let file = File::create(&temp)
        .map_err(|err| format!("无法创建临时备份文件“{}”：{err}", temp.display()))?;
    let mut zip = ZipWriter::new(file);
    let dir_options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .unix_permissions(0o755);
    zip.add_directory(format!("{SAVE_ID}/"), dir_options)
        .map_err(|err| format!("写入压缩包失败：{err}"))?;
    zip.add_directory(format!("{SAVE_ID}/saves/"), dir_options)
        .map_err(|err| format!("写入压缩包失败：{err}"))?;

    let (files, bytes) = add_directory(&mut zip, &source, &format!("{SAVE_ID}/saves"))?;
    let file = zip
        .finish()
        .map_err(|err| format!("完成压缩包失败：{err}"))?;
    file.sync_all()
        .map_err(|err| format!("刷新压缩包失败：{err}"))?;
    drop(file);
    replace_file(&temp, destination)?;

    Ok(BackupReport {
        path: destination.to_path_buf(),
        files,
        bytes,
    })
}

fn extract_zip(archive: &Path, destination: &Path) -> Result<(usize, u64), String> {
    let file = File::open(archive)
        .map_err(|err| format!("无法打开压缩包“{}”：{err}", archive.display()))?;
    let mut zip =
        ZipArchive::new(file).map_err(|err| format!("无法读取压缩包（只支持 ZIP）：{err}"))?;
    if zip.len() == 0 {
        return Err("压缩包是空的。".to_string());
    }

    let mut files = 0usize;
    let mut bytes = 0u64;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|err| format!("读取压缩包条目失败：{err}"))?;
        let entry_name = entry.name().to_string();
        let Some(relative) = entry.enclosed_name().map(|path| path.to_path_buf()) else {
            return Err(format!("压缩包包含不安全路径：{entry_name}"));
        };
        if !is_safe_relative(&relative) {
            return Err(format!("压缩包包含不安全路径：{entry_name}"));
        }
        if let Some(mode) = entry.unix_mode() {
            if mode & 0o170000 == 0o120000 {
                return Err(format!("压缩包包含符号链接，已拒绝：{entry_name}"));
            }
        }

        let output = destination.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&output)
                .map_err(|err| format!("无法创建目录“{}”：{err}", output.display()))?;
            continue;
        }

        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent)
                .map_err(|err| format!("无法创建目录“{}”：{err}", parent.display()))?;
        }
        let mut writer = File::create(&output)
            .map_err(|err| format!("无法写入“{}”：{err}", output.display()))?;
        let copied = io::copy(&mut entry, &mut writer)
            .map_err(|err| format!("解压“{entry_name}”失败：{err}"))?;
        bytes = bytes.saturating_add(copied);
        if bytes > MAX_EXTRACT_BYTES {
            return Err("压缩包解压后超过 8 GB，已停止。".to_string());
        }
        files += 1;
    }
    Ok((files, bytes))
}

fn is_safe_relative(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

fn find_save_folder(root: &Path) -> Result<Option<PathBuf>, String> {
    let mut found = None;
    let entries = fs::read_dir(root).map_err(|err| format!("无法读取临时解压目录：{err}"))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("读取临时解压目录失败：{err}"))?;
        let file_type = entry
            .file_type()
            .map_err(|err| format!("读取解压条目类型失败：{err}"))?;
        if !file_type.is_dir() {
            continue;
        }
        if entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(SAVE_ID)
        {
            if found.is_some() {
                return Err("压缩包内存在多个名为 7952987A 的目录。".to_string());
            }
            found = Some(entry.path());
        }
    }
    Ok(found)
}

fn count_other_entries(root: &Path) -> Result<usize, String> {
    let entries = fs::read_dir(root).map_err(|err| format!("无法读取临时解压目录：{err}"))?;
    let mut count = 0usize;
    for entry in entries {
        let entry = entry.map_err(|err| format!("读取临时解压目录失败：{err}"))?;
        if !entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(SAVE_ID)
        {
            count += 1;
        }
    }
    Ok(count)
}

fn replace_save_folder(data_dir: &Path, source: &Path, staging: &Path) -> Result<bool, String> {
    let target = data_dir.join(SAVE_ID);
    let saves = data_dir.join("saves");
    let held_save = staging.join("old-7952987A");
    let held_saves = staging.join("old-saves");

    let had_save = path_exists(&target);
    let had_saves = path_exists(&saves);

    if had_save {
        fs::rename(&target, &held_save).map_err(|err| {
            format!(
                "无法移走旧存档“{}”：{err}\r\n请先退出游戏后重试。",
                target.display()
            )
        })?;
    }
    if had_saves {
        if let Err(err) = fs::rename(&saves, &held_saves) {
            if had_save {
                let _ = fs::rename(&held_save, &target);
            }
            return Err(format!(
                "无法移走旧存档目录“{}”：{err}\r\n请先退出游戏后重试。",
                saves.display()
            ));
        }
    }

    if let Err(err) = move_path(source, &target) {
        remove_path(&target);
        if had_saves {
            let _ = fs::rename(&held_saves, &saves);
        }
        if had_save {
            let _ = fs::rename(&held_save, &target);
        }
        return Err(format!(
            "无法写入新存档“{}”：{err}\r\n原有存档已尝试恢复。",
            target.display()
        ));
    }

    if had_save {
        remove_path(&held_save);
    }
    if had_saves {
        remove_path(&held_saves);
    }
    Ok(had_save || had_saves)
}

fn merge_children(source: &Path, destination: &Path) -> Result<(), String> {
    let entries = fs::read_dir(source).map_err(|err| format!("无法读取临时解压目录：{err}"))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("读取解压条目失败：{err}"))?;
        let from = entry.path();
        let to = destination.join(entry.file_name());
        if !path_exists(&to) {
            move_path(&from, &to).map_err(|err| format!("无法移动到“{}”：{err}", to.display()))?;
            continue;
        }
        let from_is_dir = entry
            .file_type()
            .map_err(|err| format!("读取解压条目类型失败：{err}"))?
            .is_dir();
        let to_meta = fs::symlink_metadata(&to)
            .map_err(|err| format!("无法读取“{}”：{err}", to.display()))?;
        if from_is_dir && to_meta.is_dir() {
            merge_children(&from, &to)?;
            let _ = fs::remove_dir(&from);
        } else {
            remove_path(&to);
            move_path(&from, &to).map_err(|err| format!("无法移动到“{}”：{err}", to.display()))?;
        }
    }
    Ok(())
}

fn move_path(source: &Path, destination: &Path) -> io::Result<()> {
    match fs::rename(source, destination) {
        Ok(()) => Ok(()),
        Err(_) => {
            copy_recursive(source, destination)?;
            remove_path(source);
            Ok(())
        }
    }
}

fn copy_recursive(source: &Path, destination: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(source)?;
    if metadata.file_type().is_dir() {
        fs::create_dir_all(destination)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_recursive(&entry.path(), &destination.join(entry.file_name()))?;
        }
    } else if metadata.file_type().is_file() {
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(source, destination)?;
    }
    Ok(())
}

fn remove_path(path: &Path) {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return;
    };
    let _ = if metadata.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
}

fn path_exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

fn replace_file(source: &Path, destination: &Path) -> Result<(), String> {
    if fs::rename(source, destination).is_ok() {
        return Ok(());
    }
    fs::copy(source, destination)
        .map_err(|err| format!("无法保存备份文件“{}”：{err}", destination.display()))?;
    let _ = fs::remove_file(source);
    Ok(())
}

fn add_directory<W: Write + io::Seek>(
    zip: &mut ZipWriter<W>,
    source: &Path,
    relative: &str,
) -> Result<(usize, u64), String> {
    let mut entries: Vec<_> = fs::read_dir(source)
        .map_err(|err| format!("无法读取存档目录“{}”：{err}", source.display()))?
        .collect::<Result<_, _>>()
        .map_err(|err| format!("读取存档目录失败：{err}"))?;
    entries.sort_by_key(|entry| entry.file_name());

    let dir_options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .unix_permissions(0o755);
    let file_options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);

    let mut files = 0usize;
    let mut bytes = 0u64;
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let entry_relative = format!("{relative}/{name}");
        let metadata = fs::symlink_metadata(&path)
            .map_err(|err| format!("无法读取“{}”：{err}", path.display()))?;
        if metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0 {
            continue;
        }
        if metadata.is_dir() {
            zip.add_directory(format!("{entry_relative}/"), dir_options)
                .map_err(|err| format!("写入压缩包目录失败：{err}"))?;
            let (child_files, child_bytes) = add_directory(zip, &path, &entry_relative)?;
            files += child_files;
            bytes += child_bytes;
        } else if metadata.is_file() {
            zip.start_file(&entry_relative, file_options)
                .map_err(|err| format!("写入压缩包条目失败：{err}"))?;
            let mut file =
                File::open(&path).map_err(|err| format!("无法读取“{}”：{err}", path.display()))?;
            let copied = io::copy(&mut file, zip)
                .map_err(|err| format!("压缩“{}”失败：{err}", path.display()))?;
            files += 1;
            bytes += copied;
        }
    }
    Ok((files, bytes))
}

fn unique_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("{}-{nanos}", std::process::id())
}

struct Staging {
    path: PathBuf,
}

impl Staging {
    fn new(data_dir: &Path) -> Result<Self, String> {
        let path = data_dir.join(format!(".thatgame-import-{}", unique_token()));
        fs::create_dir_all(&path)
            .map_err(|err| format!("无法创建临时目录“{}”：{err}", path.display()))?;
        Ok(Self { path })
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        remove_path(&self.path);
    }
}

struct TempFile {
    path: PathBuf,
}

impl TempFile {
    fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        remove_path(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "thatgame-save-test-{}-{}-{tag}",
            std::process::id(),
            unique_token()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = File::create(path).unwrap();
        let mut zip = ZipWriter::new(file);
        for (name, contents) in entries {
            let options =
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            zip.start_file(*name, options).unwrap();
            zip.write_all(contents).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn backup_is_a_7952987a_zip_and_can_be_imported_back() {
        let root = temp_root("roundtrip");
        let data = root.join("data");
        let saves = data.join(SAVE_ID).join("saves");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("slot.sav"), b"first").unwrap();
        fs::create_dir_all(data.join(SAVE_ID).join("storage")).unwrap();
        fs::write(
            data.join(SAVE_ID).join("storage").join("settings.bin"),
            b"abc",
        )
        .unwrap();

        let backup = root.join("backup.zip");
        let report = backup_archive(&data, &backup).unwrap();
        assert_eq!(report.files, 1);
        assert!(backup.is_file());

        let file = File::open(&backup).unwrap();
        let mut zip = ZipArchive::new(file).unwrap();
        assert!(zip.by_name(&format!("{SAVE_ID}/")).is_ok());
        assert!(zip.by_name(&format!("{SAVE_ID}/saves/")).is_ok());
        assert!(zip.by_name(&format!("{SAVE_ID}/saves/slot.sav")).is_ok());
        assert!(zip
            .by_name(&format!("{SAVE_ID}/storage/settings.bin"))
            .is_err());

        fs::write(saves.join("slot.sav"), b"changed").unwrap();
        fs::create_dir_all(data.join("saves")).unwrap();
        fs::write(data.join("saves").join("junk"), b"x").unwrap();
        let import = import_archive(&data, &backup).unwrap();
        assert_eq!(import.layout, ImportLayout::SaveFolder);
        assert!(import.removed_existing);
        assert_eq!(
            fs::read(data.join(SAVE_ID).join("saves").join("slot.sav")).unwrap(),
            b"first"
        );
        assert!(!data.join("saves").exists());
        assert!(!data.join(SAVE_ID).join("storage").exists());

        remove_path(&root);
    }

    #[test]
    fn backup_requires_the_saves_directory() {
        let root = temp_root("no-saves");
        let data = root.join("data");
        fs::create_dir_all(data.join(SAVE_ID).join("storage")).unwrap();
        fs::write(
            data.join(SAVE_ID).join("storage").join("settings.bin"),
            b"x",
        )
        .unwrap();

        let backup = root.join("backup.zip");
        let err = backup_archive(&data, &backup).unwrap_err();
        assert!(err.contains("saves"));
        assert!(!backup.is_file());

        remove_path(&root);
    }

    #[test]
    fn import_without_7952987a_merges_into_data_root() {
        let root = temp_root("merge");
        let data = root.join("data");
        fs::create_dir_all(data.join(SAVE_ID).join("saves")).unwrap();
        fs::write(data.join(SAVE_ID).join("saves").join("keep.sav"), b"keep").unwrap();

        let archive = root.join("plain.zip");
        write_zip(
            &archive,
            &[("saves\\new.sav", b"new"), ("other.txt", b"other")],
        );
        let import = import_archive(&data, &archive).unwrap();
        assert_eq!(import.layout, ImportLayout::DataRoot);
        assert!(!import.removed_existing);
        assert_eq!(
            fs::read(data.join("saves").join("new.sav")).unwrap(),
            b"new"
        );
        assert_eq!(fs::read(data.join("other.txt")).unwrap(), b"other");
        assert_eq!(
            fs::read(data.join(SAVE_ID).join("saves").join("keep.sav")).unwrap(),
            b"keep"
        );

        remove_path(&root);
    }

    #[test]
    fn unsafe_archive_paths_are_rejected() {
        let root = temp_root("unsafe");
        let data = root.join("data");
        let archive = root.join("bad.zip");
        write_zip(&archive, &[("../escape.txt", b"no")]);
        let err = import_archive(&data, &archive).unwrap_err();
        assert!(err.contains("不安全路径"));
        assert!(!root.join("escape.txt").exists());
        remove_path(&root);
    }
}
