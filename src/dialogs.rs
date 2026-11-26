use std::path::PathBuf;

use windows::core::{w, HRESULT, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FileOpenDialog, FileSaveDialog, IFileDialog, IFileOpenDialog, IFileSaveDialog,
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_OVERWRITEPROMPT,
    FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};

const ERROR_CANCELLED_HRESULT: HRESULT = HRESULT(0x8007_04C7u32 as i32);

pub fn init_com() -> Result<(), String> {
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if hr.is_ok() || hr == HRESULT(0x8001_0106u32 as i32) {
        // S_OK, S_FALSE or RPC_E_CHANGED_MODE (apartment already initialized).
        Ok(())
    } else {
        Err(format!("初始化 COM 失败：0x{:08X}", hr.0 as u32))
    }
}

pub fn uninit_com() {
    unsafe { CoUninitialize() };
}

pub fn pick_folder(owner: HWND, title: &str) -> Result<Option<PathBuf>, String> {
    let dialog = create_dialog(title)?;
    unsafe {
        dialog
            .SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
            .map_err(|e| format!("设置文件夹对话框失败：{e}"))?;
    }
    show_and_take_path(&dialog, owner)
}

pub fn pick_exe(owner: HWND, title: &str) -> Result<Option<PathBuf>, String> {
    let dialog = create_dialog(title)?;
    let filters = [
        COMDLG_FILTERSPEC {
            pszName: w!("可执行文件 (*.exe)"),
            pszSpec: w!("*.exe"),
        },
        COMDLG_FILTERSPEC {
            pszName: w!("所有文件 (*.*)"),
            pszSpec: w!("*.*"),
        },
    ];
    unsafe {
        dialog
            .SetOptions(FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST)
            .map_err(|e| format!("设置文件对话框失败：{e}"))?;
        dialog
            .SetFileTypes(&filters)
            .map_err(|e| format!("设置文件类型过滤失败：{e}"))?;
    }
    show_and_take_path(&dialog, owner)
}

pub fn pick_zip(owner: HWND, title: &str) -> Result<Option<PathBuf>, String> {
    let dialog = create_dialog(title)?;
    let filters = [
        COMDLG_FILTERSPEC {
            pszName: w!("ZIP 压缩包 (*.zip)"),
            pszSpec: w!("*.zip"),
        },
        COMDLG_FILTERSPEC {
            pszName: w!("所有文件 (*.*)"),
            pszSpec: w!("*.*"),
        },
    ];
    unsafe {
        dialog
            .SetOptions(FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST)
            .map_err(|e| format!("设置文件对话框失败：{e}"))?;
        dialog
            .SetFileTypes(&filters)
            .map_err(|e| format!("设置文件类型过滤失败：{e}"))?;
    }
    show_and_take_path(&dialog, owner)
}

pub fn pick_json(owner: HWND, title: &str) -> Result<Option<PathBuf>, String> {
    let dialog = create_dialog(title)?;
    let filters = [
        COMDLG_FILTERSPEC {
            pszName: w!("JSON 文件 (*.json)"),
            pszSpec: w!("*.json"),
        },
        COMDLG_FILTERSPEC {
            pszName: w!("所有文件 (*.*)"),
            pszSpec: w!("*.*"),
        },
    ];
    unsafe {
        dialog
            .SetOptions(FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST)
            .map_err(|e| format!("设置文件对话框失败：{e}"))?;
        dialog
            .SetFileTypes(&filters)
            .map_err(|e| format!("设置文件类型过滤失败：{e}"))?;
    }
    show_and_take_path(&dialog, owner)
}

pub fn pick_save_zip(
    owner: HWND,
    title: &str,
    default_name: &str,
) -> Result<Option<PathBuf>, String> {
    let path = pick_save_file(owner, title, default_name, "zip", "ZIP 压缩包 (*.zip)")?;
    Ok(path.map(|path| ensure_extension(path, "zip")))
}

pub fn pick_save_json(
    owner: HWND,
    title: &str,
    default_name: &str,
) -> Result<Option<PathBuf>, String> {
    let path = pick_save_file(owner, title, default_name, "json", "JSON 文件 (*.json)")?;
    Ok(path.map(|path| ensure_extension(path, "json")))
}

fn pick_save_file(
    owner: HWND,
    title: &str,
    default_name: &str,
    extension: &str,
    filter_name: &str,
) -> Result<Option<PathBuf>, String> {
    let dialog: IFileSaveDialog =
        unsafe { CoCreateInstance(&FileSaveDialog, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| format!("创建保存对话框失败：{e}"))?;
    let title = title_wide(title);
    let default_name = title_wide(default_name);
    let extension_wide = title_wide(extension);
    let filter_name = title_wide(filter_name);
    let filter_spec = title_wide(&format!("*.{extension}"));
    let filters = [COMDLG_FILTERSPEC {
        pszName: PCWSTR(filter_name.as_ptr()),
        pszSpec: PCWSTR(filter_spec.as_ptr()),
    }];
    unsafe {
        dialog
            .SetTitle(PCWSTR(title.as_ptr()))
            .map_err(|e| format!("设置对话框标题失败：{e}"))?;
        dialog
            .SetFileName(PCWSTR(default_name.as_ptr()))
            .map_err(|e| format!("设置默认文件名失败：{e}"))?;
        dialog
            .SetDefaultExtension(PCWSTR(extension_wide.as_ptr()))
            .map_err(|e| format!("设置默认扩展名失败：{e}"))?;
        dialog
            .SetOptions(
                FOS_OVERWRITEPROMPT | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR,
            )
            .map_err(|e| format!("设置保存对话框失败：{e}"))?;
        dialog
            .SetFileTypes(&filters)
            .map_err(|e| format!("设置文件类型过滤失败：{e}"))?;
    }
    let path = show_and_take_path(&dialog, owner)?;
    Ok(path.map(|path| ensure_extension(path, extension)))
}

fn ensure_extension(path: PathBuf, extension: &str) -> PathBuf {
    if path
        .extension()
        .map(|ext| ext.eq_ignore_ascii_case(extension))
        .unwrap_or(false)
    {
        return path;
    }
    let mut name = path.into_os_string();
    name.push(".");
    name.push(extension);
    PathBuf::from(name)
}

fn create_dialog(title: &str) -> Result<IFileOpenDialog, String> {
    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }
            .map_err(|e| format!("创建文件对话框失败：{e}"))?;
    let wide = title_wide(title);
    unsafe {
        dialog
            .SetTitle(PCWSTR(wide.as_ptr()))
            .map_err(|e| format!("设置对话框标题失败：{e}"))?;
    }
    Ok(dialog)
}

fn title_wide(title: &str) -> Vec<u16> {
    title.encode_utf16().chain(std::iter::once(0)).collect()
}

fn show_and_take_path(dialog: &IFileDialog, owner: HWND) -> Result<Option<PathBuf>, String> {
    match unsafe { dialog.Show(Some(owner)) } {
        Ok(()) => {}
        Err(err) if err.code() == ERROR_CANCELLED_HRESULT => return Ok(None),
        Err(err) => return Err(format!("打开选择对话框失败：{err}")),
    }

    let item = unsafe { dialog.GetResult() }.map_err(|e| format!("读取选择结果失败：{e}"))?;
    let raw = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }
        .map_err(|e| format!("读取所选路径失败：{e}"))?;
    let text = unsafe { raw.to_string() };
    unsafe {
        CoTaskMemFree(Some(raw.0 as *const core::ffi::c_void));
    }
    let text = text.map_err(|e| format!("所选路径不是有效文本：{e}"))?;
    if text.is_empty() {
        Ok(None)
    } else {
        Ok(Some(PathBuf::from(text)))
    }
}
