use std::io::Write;
use std::path::Path;
use std::process::Command;
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::SYSTEMTIME;
use windows::Win32::Storage::FileSystem::{
    MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn local_now() -> SYSTEMTIME {
    unsafe { GetLocalTime() }
}

pub fn file_timestamp() -> String {
    let st = local_now();
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond, st.wMilliseconds
    )
}

pub fn log_time() -> String {
    let st = local_now();
    format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond)
}

pub fn pretty_timestamp() -> String {
    let st = local_now();
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
    )
}

pub fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_duration(d: Duration) -> String {
    let secs = d.as_secs();
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Write `bytes` to `path` via a temporary file and an atomic replace. On
/// Windows a plain rename fails when the destination exists, so use
/// MoveFileExW with REPLACE_EXISTING.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("创建目录失败：{}（{}）", parent.display(), e))?;
    }
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let tmp = path.with_file_name(format!("{file_name}.tmp"));
    {
        let mut file = std::fs::File::create(&tmp)
            .map_err(|e| format!("创建临时文件失败：{}（{}）", tmp.display(), e))?;
        file.write_all(bytes)
            .map_err(|e| format!("写入临时文件失败：{}（{}）", tmp.display(), e))?;
        file.sync_all()
            .map_err(|e| format!("同步临时文件失败：{}（{}）", tmp.display(), e))?;
    }
    let tmp_wide = wide(&tmp.to_string_lossy());
    let dst_wide = wide(&path.to_string_lossy());
    unsafe {
        MoveFileExW(
            PCWSTR(tmp_wide.as_ptr()),
            PCWSTR(dst_wide.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("替换文件失败：{}（{}）", path.display(), e)
    })?;
    Ok(())
}

pub fn open_folder(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    let _ = Command::new("explorer.exe").arg(path).spawn();
}

pub fn open_file(path: &Path) {
    let _ = Command::new("notepad.exe").arg(path).spawn();
}

pub fn open_url(url: &str) {
    let operation = wide("open");
    let target = wide(url);
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(operation.as_ptr()),
            PCWSTR(target.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_format() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(208_620_000_000), "194.29 GB");
    }

    #[test]
    fn duration_format() {
        assert_eq!(format_duration(Duration::from_secs(65)), "1:05");
        assert_eq!(format_duration(Duration::from_secs(3672)), "1:01:12");
    }
}
