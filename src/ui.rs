//! Native Win32 user interface.
//!
//! The launcher deliberately uses only Win32 controls: no GUI framework, no
//! web view and no runtime. The window is fixed-size and laid out in device
//! independent pixels (96 dpi base), then scaled for the current DPI.

use std::ffi::c_void;
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, GetSysColorBrush, SetBkMode, UpdateWindow, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    COLOR_WINDOW, DEFAULT_CHARSET, DEFAULT_PITCH, FF_DONTCARE, FW_NORMAL, HDC, HFONT,
    OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    InitCommonControlsEx, BST_CHECKED, BST_UNCHECKED, ICC_LINK_CLASS, ICC_PROGRESS_CLASS,
    ICC_STANDARD_CLASSES, INITCOMMONCONTROLSEX, NMHDR, NM_CLICK, NM_RETURN, PBM_SETPOS,
    PBM_SETRANGE32, PBM_SETSTATE, PBST_NORMAL, PROGRESS_CLASSW,
};
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetDlgItem, GetMessageW, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect,
    GetWindowTextLengthW, GetWindowTextW, IsDialogMessageW, IsWindow, KillTimer, LoadCursorW,
    LoadImageW, MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassW, SendMessageW,
    SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowTextW, ShowWindow, TranslateMessage,
    BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_AUTORADIOBUTTON, BS_DEFPUSHBUTTON, BS_GROUPBOX,
    BS_PUSHBUTTON, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE, ES_WANTRETURN, GWLP_USERDATA,
    HCURSOR, HICON, HMENU, ICON_BIG, ICON_SMALL, IDC_ARROW, IMAGE_ICON, LR_DEFAULTSIZE, LR_SHARED,
    MB_DEFBUTTON2, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK, MB_YESNO,
    MESSAGEBOX_STYLE, MSG, SM_CXSCREEN, SM_CXSMICON, SM_CYSCREEN, SM_CYSMICON, SW_MINIMIZE,
    SW_RESTORE, SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_CREATE,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_NCDESTROY, WM_NOTIFY, WM_SETFONT, WM_SETICON, WM_TIMER,
    WNDCLASSW, WNDCLASS_STYLES, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_CONTROLPARENT,
    WS_EX_DLGMODALFRAME, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_POPUP, WS_SYSMENU, WS_TABSTOP,
    WS_VISIBLE, WS_VSCROLL,
};

use crate::config::{self, Config, VerifyMode, GAME_EXE_NAME};
use crate::dialogs;
use crate::launch;
use crate::manifest;
use crate::params::{self, Param};
use crate::save;
use crate::util;
use crate::verify::{self, Phase, Progress};

const CLASS_NAME: PCWSTR = w!("ThatGameLauncherMainWindow");
const PARAMS_CLASS_NAME: PCWSTR = w!("ThatGameLauncherParamsWindow");
const WINDOW_TITLE: PCWSTR = w!("ThatGameLauncher - 游戏启动器");
const TIMER_ID: usize = 1;
const WM_JOB_DONE: u32 = WM_APP + 1;

const ID_GAME_DIR: i32 = 1001;
const ID_VICTORY_EXE: i32 = 1002;
const ID_DATA_DIR: i32 = 1003;
const ID_CACHE_DIR: i32 = 1004;
const ID_BROWSE_GAME: i32 = 1010;
const ID_BROWSE_VICTORY: i32 = 1011;
const ID_BROWSE_DATA: i32 = 1012;
const ID_BROWSE_CACHE: i32 = 1013;
const ID_VERIFY: i32 = 1100;
const ID_START: i32 = 1101;
const ID_BUILD: i32 = 1102;
const ID_CANCEL: i32 = 1103;
const ID_OPEN_LOG: i32 = 1104;
const ID_ABOUT: i32 = 1105;
const ID_EXIT: i32 = 1106;
const ID_OVERWRITE_SAVE: i32 = 1107;
const ID_BACKUP_SAVE: i32 = 1108;
const ID_PARAMS: i32 = 1109;
const ID_QUICK: i32 = 1200;
const ID_FULL: i32 = 1201;
const ID_SERIES: i32 = 1202;
const ID_SKIP: i32 = 1203;
const ID_REPO: i32 = 1204;
const ID_PARAMS_IMPORT: i32 = 1300;
const ID_PARAMS_EXPORT: i32 = 1301;
const ID_PARAMS_SAVE: i32 = 1302;
const ID_PARAMS_CANCEL: i32 = 1303;
const ID_PARAMS_EDIT: i32 = 1304;
const ID_PARAMS_STATUS: i32 = 1305;
const REPO_URL: &str = "https://github.com/Shaun-Fong/ThatGameLauncher";

const EMPTY_HWND: HWND = HWND(std::ptr::null_mut());

struct Controls {
    group_paths: HWND,
    group_settings: HWND,
    group_status: HWND,
    label_game: HWND,
    edit_game: HWND,
    browse_game: HWND,
    label_victory: HWND,
    edit_victory: HWND,
    browse_victory: HWND,
    label_data: HWND,
    edit_data: HWND,
    browse_data: HWND,
    label_cache: HWND,
    edit_cache: HWND,
    browse_cache: HWND,
    label_mode: HWND,
    radio_quick: HWND,
    radio_full: HWND,
    radio_skip: HWND,
    check_series: HWND,
    hint_full: HWND,
    button_params: HWND,
    label_status: HWND,
    progress: HWND,
    label_detail: HWND,
    label_counters: HWND,
    label_baseline: HWND,
    label_footer: HWND,
    button_verify: HWND,
    button_start: HWND,
    button_overwrite_save: HWND,
    button_backup_save: HWND,
    button_build: HWND,
    button_cancel: HWND,
    button_log: HWND,
    button_about: HWND,
    button_exit: HWND,
    link_repo: HWND,
}

impl Controls {
    fn new() -> Self {
        Self {
            group_paths: EMPTY_HWND,
            group_settings: EMPTY_HWND,
            group_status: EMPTY_HWND,
            label_game: EMPTY_HWND,
            edit_game: EMPTY_HWND,
            browse_game: EMPTY_HWND,
            label_victory: EMPTY_HWND,
            edit_victory: EMPTY_HWND,
            browse_victory: EMPTY_HWND,
            label_data: EMPTY_HWND,
            edit_data: EMPTY_HWND,
            browse_data: EMPTY_HWND,
            label_cache: EMPTY_HWND,
            edit_cache: EMPTY_HWND,
            browse_cache: EMPTY_HWND,
            label_mode: EMPTY_HWND,
            radio_quick: EMPTY_HWND,
            radio_full: EMPTY_HWND,
            radio_skip: EMPTY_HWND,
            check_series: EMPTY_HWND,
            hint_full: EMPTY_HWND,
            button_params: EMPTY_HWND,
            label_status: EMPTY_HWND,
            progress: EMPTY_HWND,
            label_detail: EMPTY_HWND,
            label_counters: EMPTY_HWND,
            label_baseline: EMPTY_HWND,
            label_footer: EMPTY_HWND,
            button_verify: EMPTY_HWND,
            button_start: EMPTY_HWND,
            button_overwrite_save: EMPTY_HWND,
            button_backup_save: EMPTY_HWND,
            button_build: EMPTY_HWND,
            button_cancel: EMPTY_HWND,
            button_log: EMPTY_HWND,
            button_about: EMPTY_HWND,
            button_exit: EMPTY_HWND,
            link_repo: EMPTY_HWND,
        }
    }
}

enum JobResult {
    Verify {
        result: Result<verify::VerifyReport, String>,
        log: Option<PathBuf>,
    },
    Build {
        result: Result<verify::BuildReport, String>,
        log: Option<PathBuf>,
    },
    ImportSave(Result<save::ImportReport, String>),
    BackupSave(Result<save::BackupReport, String>),
    GameExited {
        code: Option<i32>,
        log: PathBuf,
        command_line: String,
    },
}

struct AppState {
    hwnd: HWND,
    cfg: Config,
    dpi: u32,
    font: HFONT,
    controls: Controls,
    progress: Arc<Progress>,
    job_result: Arc<Mutex<Option<JobResult>>>,
    job_running: bool,
    job_cancellable: bool,
    pending_launch: bool,
    game_running: bool,
    cancel_requested: bool,
    last_log: Option<PathBuf>,
}

pub fn run() {
    if let Err(err) = run_inner() {
        message_error(None, &err, "ThatGameLauncher");
    }
}

fn run_inner() -> Result<(), String> {
    dialogs::init_com()?;
    let result = run_ui();
    dialogs::uninit_com();
    result
}

fn run_ui() -> Result<(), String> {
    let mut cfg = match Config::load() {
        Ok(cfg) => cfg,
        Err(err) => {
            message_error(None, &err, "读取配置失败");
            Config::default()
        }
    };
    autodetect_paths(&mut cfg);
    if let Err(err) = cfg.save() {
        message_warning(None, &format!("配置无法保存：{err}"), "配置");
    }

    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES | ICC_LINK_CLASS,
        };
        let _ = InitCommonControlsEx(&icc);
    }

    let hmodule =
        unsafe { GetModuleHandleW(None) }.map_err(|e| format!("获取模块句柄失败：{e}"))?;
    let hinstance = HINSTANCE(hmodule.0);
    let (icon_big, icon_small) = register_class(hinstance)?;
    register_params_class(hinstance)?;

    let system_dpi = unsafe { GetDpiForSystem() }.max(96);
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    let max_height = (screen_h - 100).max(480);
    let max_width = (screen_w - 40).max(700);
    let fit_dpi = (((max_height as f64 / 680.0).min(max_width as f64 / 900.0)) * 96.0)
        .floor()
        .max(80.0) as u32;
    let layout_dpi = system_dpi.min(fit_dpi).max(80);
    let scale = |value: i32| ((value as f64) * (layout_dpi as f64) / 96.0).round() as i32;
    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
    let ex_style = WS_EX_CONTROLPARENT;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: scale(900),
        bottom: scale(680),
    };
    unsafe { AdjustWindowRectEx(&mut rect, style, false, ex_style) }
        .map_err(|e| format!("计算窗口尺寸失败：{e}"))?;
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    let x = ((screen_w - width) / 2).max(0);
    let y = ((screen_h - height) / 2).max(0);

    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            CLASS_NAME,
            WINDOW_TITLE,
            style,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinstance),
            None,
        )
    }
    .map_err(|e| format!("创建主窗口失败：{e}"))?;

    unsafe {
        if !icon_big.is_invalid() {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_BIG as usize)),
                Some(LPARAM(icon_big.0 as isize)),
            );
        }
        if !icon_small.is_invalid() {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(ICON_SMALL as usize)),
                Some(LPARAM(icon_small.0 as isize)),
            );
        }
    }

    let state = Box::new(AppState::new(hwnd, cfg, layout_dpi));
    let state_ptr = Box::into_raw(state);
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize) };

    unsafe {
        build_controls(hwnd, &mut *state_ptr);
        (*state_ptr).refresh_baseline();
        (*state_ptr).set_busy_ui();
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
        SetTimer(Some(hwnd), TIMER_ID, 120, None);
        let _ = SetFocus(Some((*state_ptr).controls.button_start));
    }

    let mut msg = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if result.0 <= 0 {
            break;
        }
        if unsafe { IsDialogMessageW(hwnd, &msg) }.0 != 0 {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

fn load_app_icons(hinstance: HINSTANCE) -> (HICON, HICON) {
    let icon_id = PCWSTR(1 as *const u16);
    let big = unsafe {
        LoadImageW(
            Some(hinstance),
            icon_id,
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        )
    }
    .ok()
    .map(|handle| HICON(handle.0))
    .unwrap_or(HICON(std::ptr::null_mut()));
    let small = unsafe {
        LoadImageW(
            Some(hinstance),
            icon_id,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_SHARED,
        )
    }
    .ok()
    .map(|handle| HICON(handle.0))
    .unwrap_or(HICON(std::ptr::null_mut()));
    (big, small)
}

fn register_class(hinstance: HINSTANCE) -> Result<(HICON, HICON), String> {
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or(HCURSOR(std::ptr::null_mut()));
    let (icon, icon_small) = load_app_icons(hinstance);
    let wc = WNDCLASSW {
        style: WNDCLASS_STYLES(0),
        lpfnWndProc: Some(wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: icon,
        hCursor: cursor,
        hbrBackground: unsafe { GetSysColorBrush(COLOR_WINDOW) },
        lpszMenuName: PCWSTR::null(),
        lpszClassName: CLASS_NAME,
    };
    if unsafe { RegisterClassW(&wc) } == 0 {
        let code = unsafe { GetLastError() };
        return Err(format!("注册窗口类失败（错误码 {}）。", code.0));
    }
    Ok((icon, icon_small))
}

fn register_params_class(hinstance: HINSTANCE) -> Result<(), String> {
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or(HCURSOR(std::ptr::null_mut()));
    let wc = WNDCLASSW {
        style: WNDCLASS_STYLES(0),
        lpfnWndProc: Some(params_wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinstance,
        hIcon: HICON(std::ptr::null_mut()),
        hCursor: cursor,
        hbrBackground: unsafe { GetSysColorBrush(COLOR_WINDOW) },
        lpszMenuName: PCWSTR::null(),
        lpszClassName: PARAMS_CLASS_NAME,
    };
    if unsafe { RegisterClassW(&wc) } == 0 {
        let code = unsafe { GetLastError() };
        return Err(format!("注册启动参数窗口类失败（错误码 {}）。", code.0));
    }
    Ok(())
}

impl AppState {
    fn new(hwnd: HWND, cfg: Config, dpi: u32) -> Self {
        let dpi = dpi.max(80);
        let height = -(((15.0 * dpi as f64 / 96.0).round()) as i32);
        let font = unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                FW_NORMAL.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                DEFAULT_PITCH.0 as u32 | FF_DONTCARE.0 as u32,
                w!("Microsoft YaHei UI"),
            )
        };
        Self {
            hwnd,
            cfg,
            dpi,
            font,
            controls: Controls::new(),
            progress: Arc::new(Progress::new()),
            job_result: Arc::new(Mutex::new(None)),
            job_running: false,
            job_cancellable: false,
            pending_launch: false,
            game_running: false,
            cancel_requested: false,
            last_log: None,
        }
    }

    fn set_busy_ui(&self) {
        let editable = !self.job_running && !self.game_running;
        let controls = &self.controls;
        for hwnd in [
            controls.edit_game,
            controls.browse_game,
            controls.edit_victory,
            controls.browse_victory,
            controls.edit_data,
            controls.browse_data,
            controls.edit_cache,
            controls.browse_cache,
            controls.radio_quick,
            controls.radio_full,
            controls.radio_skip,
            controls.check_series,
            controls.button_params,
            controls.button_verify,
            controls.button_start,
            controls.button_overwrite_save,
            controls.button_backup_save,
            controls.button_build,
        ] {
            unsafe {
                let _ = EnableWindow(hwnd, editable);
            }
        }
        unsafe {
            let _ = EnableWindow(
                controls.button_cancel,
                self.job_running && self.job_cancellable && !self.cancel_requested,
            );
            let _ = EnableWindow(controls.button_log, true);
            let _ = EnableWindow(controls.button_about, true);
            let _ = EnableWindow(controls.button_exit, true);
        }
    }

    fn refresh_baseline(&self) {
        let text = match manifest::read_baseline() {
            Ok(Some(baseline)) => {
                let created = if baseline.created.trim().is_empty() {
                    "建立时间未知".to_string()
                } else {
                    baseline.created
                };
                format!(
                    "本地基线：{} 个文件，建立于 {}",
                    baseline.entries.len(),
                    created
                )
            }
            Ok(None) => match manifest::embedded_baseline() {
                Ok(baseline) => format!(
                    "内置基线：{} 个文件（随程序发布，可直接校验）",
                    baseline.entries.len()
                ),
                Err(err) => format!("内置基线无效（{err}）"),
            },
            Err(err) => format!("本地基线读取失败（{err}）"),
        };
        set_text(self.controls.label_baseline, &text);
    }

    fn update_mode_hint(&self) {
        let text = if is_checked(self.controls.radio_skip) {
            "跳过校验：不读取游戏文件，直接启动游戏。"
        } else if is_checked(self.controls.radio_full) {
            "完整校验会读取全部游戏文件；机械硬盘上约需 40–60 分钟。"
        } else {
            "快速校验只比对文件大小和修改时间，通常几秒完成。"
        };
        set_text(self.controls.hint_full, text);
    }

    fn sync_config(&mut self, validate: bool) -> Result<(), String> {
        self.cfg.game_dir = read_text(self.controls.edit_game).trim().to_string();
        self.cfg.victory_exe = read_text(self.controls.edit_victory).trim().to_string();
        self.cfg.data_dir = read_text(self.controls.edit_data).trim().to_string();
        self.cfg.cache_dir = read_text(self.controls.edit_cache).trim().to_string();
        self.cfg.mode = if is_checked(self.controls.radio_skip) {
            VerifyMode::Skip
        } else if is_checked(self.controls.radio_full) {
            VerifyMode::Full
        } else {
            VerifyMode::Quick
        };
        self.cfg.console_series_s = is_checked(self.controls.check_series);

        if self.cfg.data_dir.is_empty() {
            let default = config::default_data_dir().to_string_lossy().into_owned();
            self.cfg.data_dir = default.clone();
            set_text(self.controls.edit_data, &default);
        }
        if self.cfg.cache_dir.is_empty() {
            let default = config::default_cache_dir().to_string_lossy().into_owned();
            self.cfg.cache_dir = default.clone();
            set_text(self.controls.edit_cache, &default);
        }

        if validate {
            if self.cfg.game_dir.is_empty() {
                return Err("请先选择游戏目录。".to_string());
            }
            if self.cfg.victory_exe.is_empty() {
                return Err("请先选择 victory.exe。".to_string());
            }
            verify::check_game_dir(&self.cfg.game_dir_path())?;
            verify::check_victory_exe(&self.cfg.victory_exe_path())?;
            let game_exe = self.cfg.game_exe_path();
            if !game_exe.is_file() {
                return Err(format!("游戏主程序不存在：{}", game_exe.display()));
            }
            let game_dir = self.cfg.game_dir_path();
            for (label, path) in [
                ("数据目录", self.cfg.data_dir_path()),
                ("缓存目录", self.cfg.cache_dir_path()),
            ] {
                if config::path_is_within(&path, &game_dir) {
                    return Err(format!(
                        "{label}不能位于游戏目录内：{}。\r\n\
                         请改到游戏目录之外，否则运行游戏时写入的文件会让基线校验失败。",
                        path.display()
                    ));
                }
            }
        }

        let _ = self.cfg.save();
        Ok(())
    }

    fn apply_launch_params(&mut self, imported: Vec<Param>, status: &str) {
        let count = imported.len();
        self.cfg.launch_params = imported;
        if let Err(err) = self.cfg.save() {
            message_warning(
                Some(self.hwnd),
                &format!("启动参数已载入，但配置无法保存：{err}"),
                "启动参数",
            );
        }
        set_status(self, status, &format!("共 {count} 个启动参数。"));
    }

    /// Before each launch, read `<victory dir>\config.json` when it exists.
    /// An empty parameter list imports without asking; a different key set asks
    /// first; an equal key set refreshes the values silently.
    fn import_victory_launch_config(&mut self) {
        let victory = self.cfg.victory_exe_path();
        let Some(victory_dir) = victory.parent() else {
            return;
        };
        let path = victory_dir.join("config.json");
        if !path.is_file() {
            return;
        }
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) => {
                message_warning(
                    Some(self.hwnd),
                    &format!("读取启动参数配置失败：{}（{err}）", path.display()),
                    "启动参数",
                );
                return;
            }
        };
        let imported = match params::parse_json(&text) {
            Ok(params) => params,
            Err(err) => {
                message_warning(
                    Some(self.hwnd),
                    &format!("启动参数配置无效：{}（{err}）", path.display()),
                    "启动参数",
                );
                return;
            }
        };

        if self.cfg.launch_params.is_empty() {
            self.apply_launch_params(imported, "已从 victory 目录导入启动参数。");
            return;
        }
        if params::same_keys(&self.cfg.launch_params, &imported) {
            if self.cfg.launch_params != imported {
                self.apply_launch_params(imported, "已从 victory 目录更新启动参数。");
            }
            return;
        }
        if ask_yes_no(
            Some(self.hwnd),
            &format!(
                "victory 目录下的 config.json 与当前启动参数的键不一致。\r\n\r\n\
                 当前：{} 个参数\r\nconfig.json：{} 个参数\r\n\r\n\
                 是否用 config.json 重新导入？",
                self.cfg.launch_params.len(),
                imported.len()
            ),
            "启动参数不一致",
        ) {
            self.apply_launch_params(imported, "已从 victory 目录重新导入启动参数。");
        }
    }

    fn edit_launch_params(&mut self) {
        if self.job_running || self.game_running {
            return;
        }
        if let Some(updated) =
            open_params_window(self.hwnd, self.font, self.dpi, &self.cfg.launch_params)
        {
            self.cfg.launch_params = updated;
            if let Err(err) = self.cfg.save() {
                message_error(Some(self.hwnd), &err, "保存启动参数失败");
                return;
            }
            set_status(
                self,
                "启动参数已保存",
                &format!("共 {} 个参数。", self.cfg.launch_params.len()),
            );
        }
    }

    fn start_game(&mut self) {
        self.import_victory_launch_config();
        let started = match launch::start(&self.cfg) {
            Ok(started) => started,
            Err(err) => {
                set_status(self, "启动失败", &err);
                message_error(Some(self.hwnd), &err, "无法启动游戏");
                return;
            }
        };
        let launch::StartedGame {
            mut child,
            log_path,
            command_line,
            warnings,
        } = started;

        self.game_running = true;
        self.job_running = false;
        self.job_cancellable = false;
        self.pending_launch = false;
        self.cancel_requested = false;
        self.last_log = Some(log_path.clone());
        set_status(self, "游戏已启动，正在运行…", &shorten(&command_line, 110));
        self.set_busy_ui();

        let hwnd_raw = self.hwnd.0 as isize;
        let slot = Arc::clone(&self.job_result);
        let log_for_thread = log_path.clone();
        let command_for_thread = command_line.clone();
        thread::spawn(move || {
            let status = child.wait();
            let code = status.as_ref().ok().and_then(|status| status.code());
            let code_text = code
                .map(|value| value.to_string())
                .unwrap_or_else(|| "未知".to_string());
            launch::append_log(
                &log_for_thread,
                &format!("victory 已退出，退出码：{code_text}"),
            );
            if let Ok(mut slot) = slot.lock() {
                *slot = Some(JobResult::GameExited {
                    code,
                    log: log_for_thread,
                    command_line: command_for_thread,
                });
            }
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd_raw as *mut c_void)),
                    WM_JOB_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });

        if !warnings.is_empty() {
            message_warning(Some(self.hwnd), &warnings.join("\r\n"), "启动提示");
        }
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
        }
    }
}

unsafe fn build_controls(hwnd: HWND, state: &mut AppState) {
    let dpi = state.dpi;
    let s = move |value: i32| ((value as f64) * (dpi as f64) / 96.0).round() as i32;
    let font = state.font;
    let cfg = state.cfg.clone();

    state.controls.group_paths = create_control(
        hwnd,
        w!("BUTTON"),
        "路径",
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_GROUPBOX as u32),
        2001,
        s(16),
        s(12),
        s(868),
        s(130),
        font,
    );
    state.controls.group_settings = create_control(
        hwnd,
        w!("BUTTON"),
        "运行设置",
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_GROUPBOX as u32),
        2002,
        s(16),
        s(172),
        s(868),
        s(188),
        font,
    );
    state.controls.group_status = create_control(
        hwnd,
        w!("BUTTON"),
        "状态",
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_GROUPBOX as u32),
        2003,
        s(16),
        s(370),
        s(868),
        s(204),
        font,
    );

    state.controls.label_game = create_control(
        hwnd,
        w!("STATIC"),
        "游戏目录",
        WS_CHILD | WS_VISIBLE,
        3001,
        s(28),
        s(42),
        s(80),
        s(22),
        font,
    );
    state.controls.edit_game = create_control(
        hwnd,
        w!("EDIT"),
        &cfg.game_dir,
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        ID_GAME_DIR,
        s(112),
        s(38),
        s(660),
        s(26),
        font,
    );
    state.controls.browse_game = create_control(
        hwnd,
        w!("BUTTON"),
        "浏览…",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_BROWSE_GAME,
        s(780),
        s(38),
        s(90),
        s(26),
        font,
    );
    state.controls.label_victory = create_control(
        hwnd,
        w!("STATIC"),
        "victory.exe",
        WS_CHILD | WS_VISIBLE,
        3003,
        s(28),
        s(84),
        s(80),
        s(22),
        font,
    );
    state.controls.edit_victory = create_control(
        hwnd,
        w!("EDIT"),
        &cfg.victory_exe,
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        ID_VICTORY_EXE,
        s(112),
        s(80),
        s(660),
        s(26),
        font,
    );
    state.controls.browse_victory = create_control(
        hwnd,
        w!("BUTTON"),
        "浏览…",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_BROWSE_VICTORY,
        s(780),
        s(80),
        s(90),
        s(26),
        font,
    );

    state.controls.label_data = create_control(
        hwnd,
        w!("STATIC"),
        "数据目录",
        WS_CHILD | WS_VISIBLE,
        3004,
        s(28),
        s(204),
        s(80),
        s(22),
        font,
    );
    state.controls.edit_data = create_control(
        hwnd,
        w!("EDIT"),
        &cfg.data_dir,
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        ID_DATA_DIR,
        s(112),
        s(200),
        s(660),
        s(26),
        font,
    );
    state.controls.browse_data = create_control(
        hwnd,
        w!("BUTTON"),
        "浏览…",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_BROWSE_DATA,
        s(780),
        s(200),
        s(90),
        s(26),
        font,
    );

    state.controls.label_cache = create_control(
        hwnd,
        w!("STATIC"),
        "缓存目录",
        WS_CHILD | WS_VISIBLE,
        3005,
        s(28),
        s(246),
        s(80),
        s(22),
        font,
    );
    state.controls.edit_cache = create_control(
        hwnd,
        w!("EDIT"),
        &cfg.cache_dir,
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        ID_CACHE_DIR,
        s(112),
        s(242),
        s(660),
        s(26),
        font,
    );
    state.controls.browse_cache = create_control(
        hwnd,
        w!("BUTTON"),
        "浏览…",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_BROWSE_CACHE,
        s(780),
        s(242),
        s(90),
        s(26),
        font,
    );

    state.controls.label_mode = create_control(
        hwnd,
        w!("STATIC"),
        "校验模式",
        WS_CHILD | WS_VISIBLE,
        3006,
        s(28),
        s(286),
        s(80),
        s(22),
        font,
    );
    state.controls.radio_quick = create_control(
        hwnd,
        w!("BUTTON"),
        "快速校验（大小 + 修改时间）",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_AUTORADIOBUTTON as u32),
        ID_QUICK,
        s(120),
        s(282),
        s(220),
        s(24),
        font,
    );
    state.controls.radio_full = create_control(
        hwnd,
        w!("BUTTON"),
        "完整校验（全部文件 SHA-256）",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_AUTORADIOBUTTON as u32),
        ID_FULL,
        s(360),
        s(282),
        s(280),
        s(24),
        font,
    );
    state.controls.radio_skip = create_control(
        hwnd,
        w!("BUTTON"),
        "跳过校验（直接启动）",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_AUTORADIOBUTTON as u32),
        ID_SKIP,
        s(640),
        s(282),
        s(230),
        s(24),
        font,
    );
    state.controls.check_series = create_control(
        hwnd,
        w!("BUTTON"),
        "启动参数附加 --console series-s",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
        ID_SERIES,
        s(120),
        s(310),
        s(300),
        s(24),
        font,
    );
    state.controls.hint_full = create_control(
        hwnd,
        w!("STATIC"),
        "完整校验会读取全部游戏文件；机械硬盘上约需 40–60 分钟。",
        WS_CHILD | WS_VISIBLE,
        3007,
        s(112),
        s(338),
        s(740),
        s(18),
        font,
    );
    state.controls.button_params = create_control(
        hwnd,
        w!("BUTTON"),
        "启动参数…",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_PARAMS,
        s(760),
        s(304),
        s(110),
        s(26),
        font,
    );

    state.controls.label_status = create_control(
        hwnd,
        w!("STATIC"),
        "就绪。请选择游戏目录和 victory.exe。",
        WS_CHILD | WS_VISIBLE,
        4001,
        s(28),
        s(400),
        s(840),
        s(24),
        font,
    );
    state.controls.progress = create_control(
        hwnd,
        PROGRESS_CLASSW,
        "",
        WS_CHILD | WS_VISIBLE,
        4002,
        s(28),
        s(430),
        s(840),
        s(22),
        font,
    );
    unsafe {
        SendMessageW(
            state.controls.progress,
            PBM_SETRANGE32,
            Some(WPARAM(0)),
            Some(LPARAM((1000u32 << 16) as isize)),
        );
        SendMessageW(
            state.controls.progress,
            PBM_SETSTATE,
            Some(WPARAM(PBST_NORMAL as usize)),
            None,
        );
    }
    state.controls.label_detail = create_control(
        hwnd,
        w!("STATIC"),
        "—",
        WS_CHILD | WS_VISIBLE,
        4003,
        s(28),
        s(458),
        s(840),
        s(20),
        font,
    );
    state.controls.label_counters = create_control(
        hwnd,
        w!("STATIC"),
        "—",
        WS_CHILD | WS_VISIBLE,
        4004,
        s(28),
        s(482),
        s(840),
        s(20),
        font,
    );
    state.controls.label_baseline = create_control(
        hwnd,
        w!("STATIC"),
        "",
        WS_CHILD | WS_VISIBLE,
        4005,
        s(28),
        s(506),
        s(840),
        s(20),
        font,
    );
    state.controls.label_footer = create_control(
        hwnd,
        w!("STATIC"),
        &format!(
            "配置：{}\r\n日志：{}",
            config::config_path().display(),
            config::logs_dir().display()
        ),
        WS_CHILD | WS_VISIBLE,
        4006,
        s(28),
        s(526),
        s(840),
        s(36),
        font,
    );

    state.controls.button_verify = create_control(
        hwnd,
        w!("BUTTON"),
        "校验",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_VERIFY,
        s(36),
        s(592),
        s(108),
        s(34),
        font,
    );
    state.controls.button_start = create_control(
        hwnd,
        w!("BUTTON"),
        "开始游戏",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
        ID_START,
        s(156),
        s(592),
        s(108),
        s(34),
        font,
    );
    state.controls.button_overwrite_save = create_control(
        hwnd,
        w!("BUTTON"),
        "导入存档",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_OVERWRITE_SAVE,
        s(276),
        s(592),
        s(108),
        s(34),
        font,
    );
    state.controls.button_backup_save = create_control(
        hwnd,
        w!("BUTTON"),
        "备份存档",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_BACKUP_SAVE,
        s(396),
        s(592),
        s(108),
        s(34),
        font,
    );
    state.controls.button_cancel = create_control(
        hwnd,
        w!("BUTTON"),
        "取消",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_CANCEL,
        s(516),
        s(592),
        s(108),
        s(34),
        font,
    );
    state.controls.button_log = create_control(
        hwnd,
        w!("BUTTON"),
        "打开日志",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_OPEN_LOG,
        s(636),
        s(592),
        s(108),
        s(34),
        font,
    );
    state.controls.button_exit = create_control(
        hwnd,
        w!("BUTTON"),
        "退出",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_EXIT,
        s(756),
        s(592),
        s(108),
        s(34),
        font,
    );
    state.controls.link_repo = create_control(
        hwnd,
        w!("SysLink"),
        &format!("<a href=\"{REPO_URL}\">{REPO_URL}</a>"),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP,
        ID_REPO,
        s(250),
        s(638),
        s(420),
        s(22),
        font,
    );

    set_checked(state.controls.radio_quick, cfg.mode == VerifyMode::Quick);
    set_checked(state.controls.radio_full, cfg.mode == VerifyMode::Full);
    set_checked(state.controls.radio_skip, cfg.mode == VerifyMode::Skip);
    set_checked(state.controls.check_series, cfg.console_series_s);
    state.update_mode_hint();
}

fn create_control(
    parent: HWND,
    class: PCWSTR,
    text: &str,
    style: WINDOW_STYLE,
    id: i32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    font: HFONT,
) -> HWND {
    let text = util::wide(text);
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            PCWSTR(text.as_ptr()),
            style,
            x,
            y,
            width,
            height,
            Some(parent),
            Some(HMENU(id as isize as *mut c_void)),
            None,
            None,
        )
    }
    .unwrap_or(EMPTY_HWND);
    if !font.0.is_null() {
        unsafe {
            SendMessageW(
                hwnd,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
        }
    }
    hwnd
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;

    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        if !state_ptr.is_null() {
            drop(Box::from_raw(state_ptr));
        }
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }

    if state_ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *state_ptr;

    match msg {
        WM_CLOSE => {
            if state.job_running {
                let text = if state.job_cancellable {
                    "校验仍在进行。请先点击“取消”，等校验结束后再退出。"
                } else {
                    "存档操作仍在进行，请稍候完成后再退出。"
                };
                message_warning(Some(hwnd), text, "任务进行中");
                return LRESULT(0);
            }
            if state.game_running
                && !ask_yes_no(
                    Some(hwnd),
                    "游戏正在运行。退出启动器不会关闭游戏。\r\n\r\n确定退出？",
                    "游戏运行中",
                )
            {
                return LRESULT(0);
            }
            let _ = state.sync_config(false);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = KillTimer(Some(hwnd), TIMER_ID);
            PostQuitMessage(0);
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC => {
            let hdc = HDC(wparam.0 as *mut c_void);
            unsafe {
                let _ = SetBkMode(hdc, TRANSPARENT);
            }
            unsafe { LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize) }
        }
        WM_TIMER => {
            if state.job_running && state.job_cancellable {
                update_progress(state);
            }
            LRESULT(0)
        }
        WM_NOTIFY => {
            let header = lparam.0 as *const NMHDR;
            if !header.is_null()
                && unsafe { (*header).idFrom } == ID_REPO as usize
                && matches!(unsafe { (*header).code }, NM_CLICK | NM_RETURN)
            {
                util::open_url(REPO_URL);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            state.handle_command(id);
            LRESULT(0)
        }
        WM_JOB_DONE => {
            handle_job_done(state);
            LRESULT(0)
        }
        WM_CREATE => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

impl AppState {
    fn handle_command(&mut self, id: i32) {
        match id {
            ID_BROWSE_GAME => self.browse_folder(ID_GAME_DIR, "选择游戏目录"),
            ID_BROWSE_VICTORY => self.browse_exe(ID_VICTORY_EXE, "选择 victory.exe"),
            ID_BROWSE_DATA => self.browse_folder(ID_DATA_DIR, "选择数据目录（VICTORY_DATA_DIR）"),
            ID_BROWSE_CACHE => {
                self.browse_folder(ID_CACHE_DIR, "选择缓存目录（VICTORY_CACHE_DIR）")
            }
            ID_QUICK => {
                set_checked(self.controls.radio_quick, true);
                set_checked(self.controls.radio_full, false);
                set_checked(self.controls.radio_skip, false);
                self.update_mode_hint();
            }
            ID_FULL => {
                set_checked(self.controls.radio_quick, false);
                set_checked(self.controls.radio_full, true);
                set_checked(self.controls.radio_skip, false);
                self.update_mode_hint();
            }
            ID_SKIP => {
                set_checked(self.controls.radio_quick, false);
                set_checked(self.controls.radio_full, false);
                set_checked(self.controls.radio_skip, true);
                self.update_mode_hint();
            }
            ID_SERIES => {}
            ID_VERIFY => spawn_verify(self, false),
            ID_START => spawn_verify(self, true),
            ID_OVERWRITE_SAVE => self.choose_import_archive(),
            ID_BACKUP_SAVE => self.backup_save(),
            ID_PARAMS => self.edit_launch_params(),
            ID_BUILD => spawn_build(self, true),
            ID_CANCEL => self.cancel_job(),
            ID_OPEN_LOG => self.open_last_log(),
            ID_ABOUT => self.show_about(),
            ID_EXIT => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            _ => {}
        }
    }

    fn browse_folder(&mut self, control_id: i32, title: &str) {
        match dialogs::pick_folder(self.hwnd, title) {
            Ok(Some(path)) => {
                if let Ok(control) = unsafe {
                    windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(self.hwnd), control_id)
                } {
                    set_text(control, &path.to_string_lossy());
                }
            }
            Ok(None) => {}
            Err(err) => message_error(Some(self.hwnd), &err, "选择路径失败"),
        }
    }

    fn browse_exe(&mut self, control_id: i32, title: &str) {
        match dialogs::pick_exe(self.hwnd, title) {
            Ok(Some(path)) => {
                if let Ok(control) = unsafe {
                    windows::Win32::UI::WindowsAndMessaging::GetDlgItem(Some(self.hwnd), control_id)
                } {
                    set_text(control, &path.to_string_lossy());
                }
            }
            Ok(None) => {}
            Err(err) => message_error(Some(self.hwnd), &err, "选择文件失败"),
        }
    }

    fn choose_import_archive(&mut self) {
        if self.job_running || self.game_running {
            return;
        }
        if let Err(err) = self.sync_config(false) {
            message_error(Some(self.hwnd), &err, "无法导入存档");
            return;
        }
        let archive = match dialogs::pick_zip(self.hwnd, "选择要导入的存档压缩包") {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(err) => {
                message_error(Some(self.hwnd), &err, "选择压缩包失败");
                return;
            }
        };
        let question = format!(
            "将从压缩包导入存档：\r\n{}\r\n\r\n\
             如果压缩包内含顶层 7952987A 文件夹，会先删除数据目录中的 \
             7952987A 和 saves，再用压缩包内的 7952987A 覆盖；\
             否则会把压缩包内容合并到数据目录。\r\n\r\n\
             此操作不可撤销，确定继续？",
            archive.display()
        );
        if !ask_yes_no(Some(self.hwnd), &question, "导入存档") {
            return;
        }
        spawn_import_save(self, archive);
    }

    fn backup_save(&mut self) {
        if self.job_running || self.game_running {
            return;
        }
        if let Err(err) = self.sync_config(false) {
            message_error(Some(self.hwnd), &err, "无法备份存档");
            return;
        }
        let data_dir = self.cfg.data_dir_path();
        let save_root = data_dir.join(save::SAVE_ID);
        let source = save_root.join("saves");
        if !source.is_dir() {
            message_error(
                Some(self.hwnd),
                &format!("没有找到存档目录：{}", source.display()),
                "无法备份存档",
            );
            return;
        }
        let default_name = format!("{}-{}.zip", save::SAVE_ID, util::file_timestamp());
        let destination = match dialogs::pick_save_zip(
            self.hwnd,
            "备份存档（保存 7952987A 压缩包）",
            &default_name,
        ) {
            Ok(Some(path)) => path,
            Ok(None) => return,
            Err(err) => {
                message_error(Some(self.hwnd), &err, "选择保存位置失败");
                return;
            }
        };
        if config::path_is_within(&destination, &save_root) {
            message_error(
                Some(self.hwnd),
                "备份文件不能放在 7952987A 存档目录内。",
                "无法备份存档",
            );
            return;
        }
        spawn_backup_save(self, destination);
    }

    fn cancel_job(&mut self) {
        if !self.job_running || !self.job_cancellable || self.cancel_requested {
            return;
        }
        self.cancel_requested = true;
        self.progress.request_cancel();
        set_status(self, "正在取消…", "等待当前文件读取结束。");
        self.set_busy_ui();
    }

    fn open_last_log(&self) {
        if let Some(path) = &self.last_log {
            if path.is_file() {
                util::open_file(path);
                return;
            }
        }
        util::open_folder(&config::logs_dir());
    }

    fn show_about(&self) {
        let text = format!(
            "ThatGameLauncher {}\r\n\r\n\
             原生 Win32 启动器，启动前校验游戏目录完整性。\r\n\
             快速校验默认只比对文件大小与修改时间；元数据不同的文件再计算 SHA-256。\r\n\
             完整校验会读取全部文件；跳过校验则直接启动。\r\n\r\n\
             配置：{}\r\n本地基线：{}\r\n内置基线：随程序发布\r\n日志：{}",
            env!("CARGO_PKG_VERSION"),
            config::config_path().display(),
            config::baseline_path().display(),
            config::logs_dir().display()
        );
        message_info(Some(self.hwnd), &text, "关于 ThatGameLauncher");
    }
}

fn prepare_save_job(state: &mut AppState, status: &str, detail: &str) {
    state.job_running = true;
    state.job_cancellable = false;
    state.pending_launch = false;
    state.cancel_requested = false;
    state.progress.reset();
    if let Ok(mut slot) = state.job_result.lock() {
        *slot = None;
    }
    unsafe {
        SendMessageW(state.controls.progress, PBM_SETPOS, Some(WPARAM(0)), None);
    }
    set_text(state.controls.label_counters, "—");
    set_status(state, status, detail);
    state.set_busy_ui();
}

fn spawn_import_save(state: &mut AppState, archive: PathBuf) {
    let data_dir = state.cfg.data_dir_path();
    prepare_save_job(
        state,
        "正在导入存档…",
        "正在解压并检查压缩包；请勿关闭启动器。",
    );

    let slot = Arc::clone(&state.job_result);
    let hwnd_raw = state.hwnd.0 as isize;
    thread::spawn(move || {
        let result = save::import_archive(&data_dir, &archive);
        if let Ok(mut slot) = slot.lock() {
            *slot = Some(JobResult::ImportSave(result));
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_raw as *mut c_void)),
                WM_JOB_DONE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

fn spawn_backup_save(state: &mut AppState, destination: PathBuf) {
    let data_dir = state.cfg.data_dir_path();
    prepare_save_job(
        state,
        "正在备份存档…",
        "正在压缩 7952987A\\saves；请勿关闭启动器。",
    );

    let slot = Arc::clone(&state.job_result);
    let hwnd_raw = state.hwnd.0 as isize;
    thread::spawn(move || {
        let result = save::backup_archive(&data_dir, &destination);
        if let Ok(mut slot) = slot.lock() {
            *slot = Some(JobResult::BackupSave(result));
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_raw as *mut c_void)),
                WM_JOB_DONE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

fn spawn_verify(state: &mut AppState, launch_after: bool) {
    if state.job_running || state.game_running {
        return;
    }
    if let Err(err) = state.sync_config(true) {
        message_error(Some(state.hwnd), &err, "无法开始校验");
        return;
    }
    if state.cfg.mode == VerifyMode::Skip {
        if launch_after {
            state.start_game();
        } else {
            set_status(
                state,
                "已跳过校验",
                "当前模式为跳过校验；如需读取文件，请选择快速或完整校验。",
            );
        }
        return;
    }
    if state.cfg.mode == VerifyMode::Full && !confirm_full_verify(state.hwnd) {
        return;
    }

    state.pending_launch = launch_after;
    state.job_running = true;
    state.job_cancellable = true;
    state.cancel_requested = false;
    state.progress.reset();
    state.progress.set_phase(Phase::Scanning);
    if let Ok(mut slot) = state.job_result.lock() {
        *slot = None;
    }
    set_status(
        state,
        "正在校验…",
        if launch_after {
            "校验通过后将自动启动游戏。"
        } else {
            "正在读取游戏目录信息。"
        },
    );
    state.set_busy_ui();

    let cfg = state.cfg.clone();
    let progress = Arc::clone(&state.progress);
    let slot = Arc::clone(&state.job_result);
    let hwnd_raw = state.hwnd.0 as isize;
    thread::spawn(move || {
        let result = verify::run_verify(&cfg, &progress);
        let log = result
            .as_ref()
            .ok()
            .and_then(|report| verify::write_verify_log(report).ok());
        if let Ok(mut slot) = slot.lock() {
            *slot = Some(JobResult::Verify { result, log });
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_raw as *mut c_void)),
                WM_JOB_DONE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

fn spawn_build(state: &mut AppState, ask_first: bool) {
    if state.job_running || state.game_running {
        return;
    }
    if let Err(err) = state.sync_config(true) {
        message_error(Some(state.hwnd), &err, "无法建立基线");
        return;
    }
    if ask_first && !confirm_build_baseline(state.hwnd) {
        return;
    }

    state.pending_launch = false;
    state.job_running = true;
    state.job_cancellable = true;
    state.cancel_requested = false;
    state.progress.reset();
    state.progress.set_phase(Phase::Scanning);
    if let Ok(mut slot) = state.job_result.lock() {
        *slot = None;
    }
    set_status(
        state,
        "正在建立基线…",
        "将完整读取游戏目录；机械硬盘上约需 40–60 分钟，可随时取消并保留进度。",
    );
    state.set_busy_ui();

    let game_dir = state.cfg.game_dir_path();
    let progress = Arc::clone(&state.progress);
    let slot = Arc::clone(&state.job_result);
    let hwnd_raw = state.hwnd.0 as isize;
    thread::spawn(move || {
        let result = verify::build_baseline(&game_dir, &progress);
        let log = result
            .as_ref()
            .ok()
            .and_then(|report| verify::write_build_log(report).ok());
        if let Ok(mut slot) = slot.lock() {
            *slot = Some(JobResult::Build { result, log });
        }
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_raw as *mut c_void)),
                WM_JOB_DONE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    });
}

fn handle_job_done(state: &mut AppState) {
    let result = match state.job_result.lock() {
        Ok(mut slot) => slot.take(),
        Err(_) => None,
    };
    let Some(result) = result else {
        return;
    };

    match result {
        JobResult::Verify { result, log } => handle_verify_done(state, result, log),
        JobResult::Build { result, log } => handle_build_done(state, result, log),
        JobResult::ImportSave(result) => handle_import_save_done(state, result),
        JobResult::BackupSave(result) => handle_backup_save_done(state, result),
        JobResult::GameExited {
            code,
            log,
            command_line,
        } => handle_game_exited(state, code, log, command_line),
    }
}

fn handle_verify_done(
    state: &mut AppState,
    result: Result<verify::VerifyReport, String>,
    log: Option<PathBuf>,
) {
    let launch_after = state.pending_launch;
    state.pending_launch = false;
    state.job_running = false;
    state.job_cancellable = false;
    state.cancel_requested = false;
    if log.is_some() {
        state.last_log = log.clone();
    }

    match result {
        Ok(report) => {
            if report.cancelled {
                set_status(state, "校验已取消", "游戏不会启动。");
            } else if report.ok() {
                set_status(
                    state,
                    "校验通过",
                    &format!(
                        "{} 个文件，用时 {}。{}",
                        report.total_files,
                        util::format_duration(report.elapsed),
                        if report.baseline_embedded {
                            "使用内置基线。"
                        } else {
                            ""
                        }
                    ),
                );
                if launch_after {
                    state.start_game();
                } else {
                    let text = format!(
                        "{}\r\n\r\n日志：{}",
                        report.text(8),
                        log.as_ref()
                            .map(|path| path.display().to_string())
                            .unwrap_or_else(|| "（未写入）".to_string())
                    );
                    message_info(Some(state.hwnd), &text, "校验通过");
                }
            } else {
                set_status(
                    state,
                    "校验失败，游戏未启动",
                    &format!("共 {} 个问题。", report.issues.len()),
                );
                let text = format!(
                    "{}\r\n\r\n日志：{}",
                    report.text(12),
                    log.as_ref()
                        .map(|path| path.display().to_string())
                        .unwrap_or_else(|| "（未写入）".to_string())
                );
                message_error(Some(state.hwnd), &text, "游戏文件校验失败");
            }
        }
        Err(err) => {
            set_status(state, "校验未完成", &err);
            if err.contains("尚未建立基线") {
                let question = format!(
                    "{err}\r\n\r\n现在建立基线吗？\r\n\
                     建立基线需要完整读取游戏目录；机械硬盘上约需 40–60 分钟，可随时取消并保留进度。"
                );
                if ask_yes_no(Some(state.hwnd), &question, "需要先建立基线") {
                    spawn_build(state, false);
                    state.set_busy_ui();
                    return;
                }
            } else {
                message_error(Some(state.hwnd), &err, "校验失败");
            }
        }
    }

    state.set_busy_ui();
}

fn handle_build_done(
    state: &mut AppState,
    result: Result<verify::BuildReport, String>,
    log: Option<PathBuf>,
) {
    state.job_running = false;
    state.job_cancellable = false;
    state.cancel_requested = false;
    if log.is_some() {
        state.last_log = log.clone();
    }
    state.refresh_baseline();

    match result {
        Ok(report) => {
            if report.cancelled {
                set_status(
                    state,
                    "建立基线已取消",
                    "进度已保存；下次建立时会从断点继续。",
                );
            } else {
                set_status(
                    state,
                    "基线已建立",
                    &format!(
                        "{} 个文件，用时 {}。",
                        report.total_files,
                        util::format_duration(report.elapsed)
                    ),
                );
            }
            let text = format!(
                "{}\r\n\r\n日志：{}",
                report.text(),
                log.as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "（未写入）".to_string())
            );
            message_info(Some(state.hwnd), &text, "基线");
        }
        Err(err) => {
            set_status(state, "建立基线失败", &err);
            message_error(Some(state.hwnd), &err, "建立基线失败");
        }
    }
    state.set_busy_ui();
}

fn handle_import_save_done(state: &mut AppState, result: Result<save::ImportReport, String>) {
    state.job_running = false;
    state.job_cancellable = false;
    state.cancel_requested = false;
    match result {
        Ok(report) => {
            set_status(
                state,
                "存档已导入",
                &format!(
                    "{} 个文件，{}。",
                    report.files,
                    util::format_bytes(report.bytes)
                ),
            );
            message_info(Some(state.hwnd), &report.text(), "导入存档完成");
        }
        Err(err) => {
            set_status(state, "导入存档失败", &err);
            message_error(Some(state.hwnd), &err, "导入存档失败");
        }
    }
    state.set_busy_ui();
}

fn handle_backup_save_done(state: &mut AppState, result: Result<save::BackupReport, String>) {
    state.job_running = false;
    state.job_cancellable = false;
    state.cancel_requested = false;
    match result {
        Ok(report) => {
            set_status(state, "存档已备份", &report.path.display().to_string());
            message_info(Some(state.hwnd), &report.text(), "备份存档完成");
        }
        Err(err) => {
            set_status(state, "备份存档失败", &err);
            message_error(Some(state.hwnd), &err, "备份存档失败");
        }
    }
    state.set_busy_ui();
}

fn handle_game_exited(state: &mut AppState, code: Option<i32>, log: PathBuf, command_line: String) {
    state.game_running = false;
    state.job_running = false;
    state.job_cancellable = false;
    state.cancel_requested = false;
    state.last_log = Some(log.clone());
    unsafe {
        let _ = ShowWindow(state.hwnd, SW_RESTORE);
        let _ = SetForegroundWindow(state.hwnd);
    }
    let code_text = code
        .map(|value| value.to_string())
        .unwrap_or_else(|| "未知".to_string());
    set_status(
        state,
        &format!("游戏已退出（退出码 {code_text}）"),
        &shorten(&command_line, 110),
    );
    state.set_busy_ui();

    if code != Some(0) {
        message_warning(
            Some(state.hwnd),
            &format!("victory 退出码：{code_text}\r\n\r\n日志：{}", log.display()),
            "游戏进程已结束",
        );
    }
}

struct ParamsState {
    hwnd: HWND,
    font: HFONT,
    dpi: u32,
    edit: HWND,
    status: HWND,
    result: Option<Vec<Param>>,
}

fn open_params_window(owner: HWND, font: HFONT, dpi: u32, current: &[Param]) -> Option<Vec<Param>> {
    let hmodule = unsafe { GetModuleHandleW(None) }.ok()?;
    let hinstance = HINSTANCE(hmodule.0);
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    let ex_style = WS_EX_DLGMODALFRAME | WS_EX_CONTROLPARENT;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: ((720.0 * dpi as f64) / 96.0).round() as i32,
        bottom: ((520.0 * dpi as f64) / 96.0).round() as i32,
    };
    if let Err(err) = unsafe { AdjustWindowRectEx(&mut rect, style, false, ex_style) } {
        message_error(
            Some(owner),
            &format!("计算启动参数窗口尺寸失败：{err}"),
            "启动参数",
        );
        return None;
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    let mut owner_rect = RECT::default();
    let centered = unsafe { GetWindowRect(owner, &mut owner_rect) }.is_ok();
    let (x, y) = if centered {
        (
            owner_rect.left + ((owner_rect.right - owner_rect.left) - width) / 2,
            owner_rect.top + ((owner_rect.bottom - owner_rect.top) - height) / 2,
        )
    } else {
        (
            (unsafe { GetSystemMetrics(SM_CXSCREEN) } - width) / 2,
            (unsafe { GetSystemMetrics(SM_CYSCREEN) } - height) / 2,
        )
    };

    let hwnd = match unsafe {
        CreateWindowExW(
            ex_style,
            PARAMS_CLASS_NAME,
            w!("启动参数设置"),
            style,
            x.max(0),
            y.max(0),
            width,
            height,
            Some(owner),
            None,
            Some(hinstance),
            None,
        )
    } {
        Ok(hwnd) => hwnd,
        Err(err) => {
            message_error(
                Some(owner),
                &format!("创建启动参数窗口失败：{err}"),
                "启动参数",
            );
            return None;
        }
    };

    let state = Box::new(ParamsState {
        hwnd,
        font,
        dpi,
        edit: EMPTY_HWND,
        status: EMPTY_HWND,
        result: None,
    });
    let state_ptr = Box::into_raw(state);
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize) };

    unsafe {
        build_params_controls(hwnd, &mut *state_ptr, &params::to_lines(current));
        if let Ok(edit) = GetDlgItem(Some(hwnd), ID_PARAMS_EDIT) {
            (*state_ptr).edit = edit;
        }
        if let Ok(status) = GetDlgItem(Some(hwnd), ID_PARAMS_STATUS) {
            (*state_ptr).status = status;
        }
        set_text(
            (*state_ptr).status,
            &format!(
                "当前 {} 个参数；修改后点击“保存”，导入/导出使用 JSON 对象。",
                current.len()
            ),
        );
        let _ = EnableWindow(owner, false);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
        let _ = SetFocus(Some((*state_ptr).edit));
    }

    let mut msg = MSG::default();
    while unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        let result = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        if result.0 <= 0 {
            break;
        }
        if unsafe { IsDialogMessageW(hwnd, &msg) }.0 != 0 {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        let _ = unsafe { DestroyWindow(hwnd) };
    }
    unsafe {
        let _ = EnableWindow(owner, true);
        let _ = SetForegroundWindow(owner);
    }

    let state = unsafe { Box::from_raw(state_ptr) };
    state.result
}

unsafe fn build_params_controls(hwnd: HWND, state: &mut ParamsState, initial: &str) {
    let dpi = state.dpi;
    let s = move |value: i32| ((value as f64) * (dpi as f64) / 96.0).round() as i32;
    let font = state.font;

    create_control(
        hwnd,
        w!("STATIC"),
        "每行一个参数，格式：键=值。默认只发送 VICTORY_LOG=info。\r\n\
         值作为环境变量传给 victory；VICTORY_GAME_DIR、VICTORY_DATA_DIR、VICTORY_CACHE_DIR 由启动器单独设置。",
        WS_CHILD | WS_VISIBLE,
        0,
        s(16),
        s(14),
        s(688),
        s(40),
        font,
    );
    state.edit = create_control(
        hwnd,
        w!("EDIT"),
        initial,
        WS_CHILD
            | WS_VISIBLE
            | WS_TABSTOP
            | WS_BORDER
            | WS_VSCROLL
            | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32),
        ID_PARAMS_EDIT,
        s(16),
        s(60),
        s(688),
        s(378),
        font,
    );
    state.status = create_control(
        hwnd,
        w!("STATIC"),
        "修改后点击“保存”；导入/导出使用 JSON 对象。",
        WS_CHILD | WS_VISIBLE,
        ID_PARAMS_STATUS,
        s(16),
        s(444),
        s(688),
        s(20),
        font,
    );
    create_control(
        hwnd,
        w!("BUTTON"),
        "导入…",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_PARAMS_IMPORT,
        s(16),
        s(474),
        s(110),
        s(32),
        font,
    );
    create_control(
        hwnd,
        w!("BUTTON"),
        "导出…",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_PARAMS_EXPORT,
        s(134),
        s(474),
        s(110),
        s(32),
        font,
    );
    create_control(
        hwnd,
        w!("BUTTON"),
        "保存",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
        ID_PARAMS_SAVE,
        s(478),
        s(474),
        s(100),
        s(32),
        font,
    );
    create_control(
        hwnd,
        w!("BUTTON"),
        "取消",
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        ID_PARAMS_CANCEL,
        s(586),
        s(474),
        s(100),
        s(32),
        font,
    );
}

unsafe extern "system" fn params_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ParamsState;
            if ptr.is_null() {
                return LRESULT(0);
            }
            let state = &mut *ptr;
            match (wparam.0 & 0xFFFF) as i32 {
                ID_PARAMS_IMPORT => params_import(state),
                ID_PARAMS_EXPORT => params_export(state),
                ID_PARAMS_SAVE => {
                    let edit = GetDlgItem(Some(hwnd), ID_PARAMS_EDIT).unwrap_or(state.edit);
                    match params::parse_lines(&read_text(edit)) {
                        Ok(updated) => {
                            state.result = Some(updated);
                            let _ = DestroyWindow(hwnd);
                        }
                        Err(err) => {
                            message_error(
                                Some(state.hwnd),
                                &format!("启动参数格式有误：{err}"),
                                "启动参数",
                            );
                            let _ = SetFocus(Some(state.edit));
                        }
                    }
                }
                ID_PARAMS_CANCEL => {
                    let _ = DestroyWindow(hwnd);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC => {
            let hdc = HDC(lparam.0 as *mut c_void);
            unsafe {
                SetBkMode(hdc, TRANSPARENT);
            }
            LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn params_import(state: &mut ParamsState) {
    let path = match dialogs::pick_json(state.hwnd, "导入启动参数") {
        Ok(Some(path)) => path,
        Ok(None) => return,
        Err(err) => {
            message_error(Some(state.hwnd), &err, "导入启动参数失败");
            return;
        }
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(err) => {
            message_error(
                Some(state.hwnd),
                &format!("读取 JSON 失败：{}（{err}）", path.display()),
                "导入启动参数失败",
            );
            return;
        }
    };
    match params::parse_json(&text) {
        Ok(imported) => {
            set_text(state.edit, &params::to_lines(&imported));
            set_text(
                state.status,
                &format!("已导入 {} 个参数：{}", imported.len(), path.display()),
            );
        }
        Err(err) => message_error(
            Some(state.hwnd),
            &format!("JSON 启动参数无效：{err}"),
            "导入启动参数失败",
        ),
    }
}

fn params_export(state: &mut ParamsState) {
    let parsed = match params::parse_lines(&read_text(state.edit)) {
        Ok(parsed) => parsed,
        Err(err) => {
            message_error(
                Some(state.hwnd),
                &format!("启动参数格式有误：{err}"),
                "导出启动参数失败",
            );
            return;
        }
    };
    let path = match dialogs::pick_save_json(state.hwnd, "导出启动参数", "launch-params.json")
    {
        Ok(Some(path)) => path,
        Ok(None) => return,
        Err(err) => {
            message_error(Some(state.hwnd), &err, "导出启动参数失败");
            return;
        }
    };
    let json = params::to_json(&parsed);
    match util::atomic_write(&path, json.as_bytes()) {
        Ok(()) => set_text(
            state.status,
            &format!("已导出 {} 个参数：{}", parsed.len(), path.display()),
        ),
        Err(err) => message_error(
            Some(state.hwnd),
            &format!("写入 JSON 失败：{err}"),
            "导出启动参数失败",
        ),
    }
}

fn update_progress(state: &AppState) {
    let snapshot = state.progress.snapshot();
    let (done, total) = if snapshot.bytes_total > 0 {
        (snapshot.bytes_done, snapshot.bytes_total)
    } else {
        (snapshot.files_done, snapshot.files_total)
    };
    let percent = if total > 0 {
        ((done.min(total) * 100) / total) as u32
    } else {
        0
    };
    unsafe {
        SendMessageW(
            state.controls.progress,
            PBM_SETPOS,
            Some(WPARAM((percent as usize) * 10)),
            None,
        );
    }

    let phase = match snapshot.phase {
        Phase::Idle => "准备中…",
        Phase::Scanning => "正在扫描游戏目录…",
        Phase::Checking => "正在比对文件…",
        Phase::Hashing => "正在计算 SHA-256…",
        Phase::Building => "正在建立基线…",
        Phase::Done => "完成",
    };
    set_text(state.controls.label_status, &format!("{phase}  {percent}%"));

    if snapshot.files_total > 0 {
        let counters = if snapshot.bytes_total > 0 {
            format!(
                "文件 {}/{}   数据 {}/{}",
                snapshot.files_done,
                snapshot.files_total,
                util::format_bytes(snapshot.bytes_done),
                util::format_bytes(snapshot.bytes_total)
            )
        } else {
            format!("文件 {}/{}", snapshot.files_done, snapshot.files_total)
        };
        set_text(state.controls.label_counters, &counters);
    } else {
        set_text(state.controls.label_counters, "—");
    }
    let detail = shorten(&snapshot.current, 120);
    set_text(
        state.controls.label_detail,
        if detail.is_empty() { "—" } else { &detail },
    );
}

fn set_status(state: &AppState, status: &str, detail: &str) {
    set_text(state.controls.label_status, status);
    set_text(state.controls.label_detail, detail);
}

fn set_text(hwnd: HWND, text: &str) {
    if hwnd == EMPTY_HWND {
        return;
    }
    let text = util::wide(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(text.as_ptr()));
    }
}

fn read_text(hwnd: HWND) -> String {
    if hwnd == EMPTY_HWND {
        return String::new();
    }
    let length = unsafe { GetWindowTextLengthW(hwnd) };
    if length <= 0 {
        return String::new();
    }
    let mut buffer = vec![0u16; length as usize + 1];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    let copied = copied.max(0) as usize;
    String::from_utf16_lossy(&buffer[..copied.min(length as usize)])
}

fn is_checked(hwnd: HWND) -> bool {
    if hwnd == EMPTY_HWND {
        return false;
    }
    let result = unsafe { SendMessageW(hwnd, BM_GETCHECK, None, None) };
    result.0 as u32 == BST_CHECKED.0
}

fn set_checked(hwnd: HWND, checked: bool) {
    if hwnd == EMPTY_HWND {
        return;
    }
    let state = if checked { BST_CHECKED } else { BST_UNCHECKED };
    unsafe {
        SendMessageW(hwnd, BM_SETCHECK, Some(WPARAM(state.0 as usize)), None);
    }
}

fn confirm_full_verify(owner: HWND) -> bool {
    ask_yes_no(
        Some(owner),
        "完整校验会逐个读取游戏文件并计算 SHA-256。\r\n\
         游戏目录约 208 GB，机械硬盘上约需 40–60 分钟。\r\n\r\n\
         继续完整校验？",
        "完整校验",
    )
}

fn confirm_build_baseline(owner: HWND) -> bool {
    ask_yes_no(
        Some(owner),
        "建立基线必须完整读取游戏目录中的所有文件。\r\n\
         在机械硬盘上约需 40–60 分钟。期间可以取消，已读取部分会保留。\r\n\r\n\
         现在开始建立基线？",
        "建立基线",
    )
}

fn autodetect_paths(cfg: &mut Config) {
    if cfg.game_dir.trim().is_empty() {
        let candidate = config::app_root();
        if candidate.join(GAME_EXE_NAME).is_file() {
            cfg.game_dir = candidate.to_string_lossy().into_owned();
        }
    }
    if cfg.victory_exe.trim().is_empty() {
        let candidate = config::app_root().join("victory.exe");
        if candidate.is_file() {
            cfg.victory_exe = candidate.to_string_lossy().into_owned();
        }
    }
}

fn shorten(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars || max_chars < 8 {
        return text.to_string();
    }
    let half = max_chars / 2;
    let head: String = chars[..half].iter().collect();
    let tail: String = chars[chars.len() - half..].iter().collect();
    format!("{head}…{tail}")
}

fn message_box(owner: Option<HWND>, text: &str, caption: &str, style: MESSAGEBOX_STYLE) -> i32 {
    let text = util::wide(text);
    let caption = util::wide(caption);
    unsafe {
        MessageBoxW(
            owner,
            PCWSTR(text.as_ptr()),
            PCWSTR(caption.as_ptr()),
            style,
        )
        .0
    }
}

fn message_error(owner: Option<HWND>, text: &str, caption: &str) {
    message_box(owner, text, caption, MB_OK | MB_ICONERROR);
}

fn message_warning(owner: Option<HWND>, text: &str, caption: &str) {
    message_box(owner, text, caption, MB_OK | MB_ICONWARNING);
}

fn message_info(owner: Option<HWND>, text: &str, caption: &str) {
    message_box(owner, text, caption, MB_OK | MB_ICONINFORMATION);
}

fn ask_yes_no(owner: Option<HWND>, text: &str, caption: &str) -> bool {
    message_box(
        owner,
        text,
        caption,
        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
    ) == 6
}
