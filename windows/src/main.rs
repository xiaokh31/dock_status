//! Dock 实时看板的 Windows 桌面壁纸版：显示在桌面图标后面，托盘图标里有菜单。
#![windows_subsystem = "windows"]

mod boss;
mod desktop;
mod draw;
mod net;
mod settings;
mod state;
mod update;

use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use desktop::Monitor;
use state::View;
use update::Outcome;

const WM_STATE: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
/// 更新检查有了结果，wParam 是 Outcome
const WM_UPDATE: u32 = WM_APP + 3;
const TIMER: usize = 1;
/// 每 5 秒检查一次：时间文字、屏幕、图标、桌面层有没有变化，没变就不重画
const CHECK_MS: u32 = 5000;

const CMD_UPDATE: usize = 1;
const CMD_ICONS: usize = 2;
const CMD_AUTOSTART: usize = 3;
const CMD_EXIT: usize = 4;
const CMD_CHECK: usize = 5;
const CMD_BOSS: usize = 6;
const CMD_ABOUT: usize = 7;
const CMD_MONITOR: usize = 100;

const TITLE: &str = "Dock 实时看板 Live Dock Status";

static CONTROLLER: AtomicIsize = AtomicIsize::new(0);
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

struct App {
    board: HWND,
    layer: Option<desktop::Layer>,
    /// 窗口在屏幕上的位置，和看板内容可用的区域（窗口坐标）
    full: RECT,
    area: RECT,
    view: Option<View>,
}

thread_local! {
    static APP: RefCell<App> = const { RefCell::new(App {
        board: null_mut(),
        layer: None,
        full: RECT { left: 0, top: 0, right: 0, bottom: 0 },
        area: RECT { left: 0, top: 0, right: 0, bottom: 0 },
        view: None,
    }) };
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn main() {
    unsafe {
        // 只允许运行一个
        let running = CreateMutexW(null(), 0, wide("BestarDock.Board").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        draw::load_fonts();

        let instance = GetModuleHandleW(null());
        for (class, proc) in [("BestarDockController", controller_proc as _), ("BestarDockBoard", board_proc as _)] {
            let class = wide(class);
            let info = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..std::mem::zeroed()
            };
            RegisterClassW(&info);
        }

        TASKBAR_CREATED.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Ordering::Relaxed);
        // 隐藏的主窗口，负责托盘图标、定时器和系统通知
        let controller = CreateWindowExW(
            0, wide("BestarDockController").as_ptr(), wide(TITLE).as_ptr(), WS_POPUP,
            0, 0, 0, 0, null_mut(), null_mut(), instance, null(),
        );
        if controller.is_null() {
            return;
        }
        CONTROLLER.store(controller as isize, Ordering::Relaxed);
        add_tray(controller);
        boss::start();
        refresh();
        SetTimer(controller, TIMER, CHECK_MS, None);
        net::start(|| {
            PostMessageW(CONTROLLER.load(Ordering::Relaxed) as HWND, WM_STATE, 0, 0);
        });
        update::start(|| post_outcome(Outcome::Ready));

        let mut message = std::mem::zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        // 先让出“只运行一个”的位置，新版才能启动
        CloseHandle(running);
        update::restart();
    }
}

fn post_outcome(outcome: Outcome) {
    unsafe { PostMessageW(CONTROLLER.load(Ordering::Relaxed) as HWND, WM_UPDATE, outcome as WPARAM, 0) };
}

// ---- 看板窗口 ----

fn chosen(monitors: &[Monitor]) -> Option<&Monitor> {
    let name = settings::monitor();
    monitors
        .iter()
        .find(|m| Some(&m.name) == name.as_ref())
        .or_else(|| monitors.iter().find(|m| m.primary))
        .or(monitors.first())
}

fn current_view() -> View {
    let clock = unsafe {
        let mut now = std::mem::zeroed();
        GetLocalTime(&mut now);
        format!("{:02}:{:02}", now.wHour, now.wMinute)
    };
    let shared = net::shared();
    let now = match (&shared.state, shared.received) {
        (Some(state), Some(received)) => state.now + received.elapsed().as_millis() as i64,
        _ => 0,
    };
    View::new(shared.state.as_ref(), now, clock, shared.online)
}

/// 检查所有可能变化的东西，需要时才重建窗口、移动或重画。
/// 创建和移动窗口时系统会回调 board_proc，所以那时不能借用着 APP
fn refresh() {
    let (mut board, mut layer) = APP.with_borrow_mut(|app| (app.board, app.layer.take()));

    // 资源管理器重启后，看板窗口会跟着消失，这里重新放回去
    let alive = unsafe { IsWindow(board) != 0 } && layer.as_ref().is_some_and(|l| unsafe { IsWindow(l.parent) != 0 });
    let mut moved = false;
    if !alive {
        if unsafe { IsWindow(board) != 0 } {
            unsafe { DestroyWindow(board) };
        }
        board = null_mut();
        layer = desktop::layer();
        if let Some(layer) = &layer {
            board = create_board(layer.parent);
            moved = true;
        }
    }

    let monitors = desktop::monitors();
    if let (false, Some(layer), Some(monitor)) = (board.is_null(), &layer, chosen(&monitors)) {
        let full = monitor.full;
        let mut area = RECT {
            left: monitor.work.left - full.left,
            top: monitor.work.top - full.top,
            right: monitor.work.right - full.left,
            bottom: monitor.work.bottom - full.top,
        };
        if monitor.primary && settings::avoid_icons() {
            area.left += desktop::icons_width(&monitor.work);
        }
        let view = current_view();

        let (place, repaint) = APP.with_borrow_mut(|app| {
            let place = moved || !same(&app.full, &full);
            let repaint = place || !same(&app.area, &area) || app.view.as_ref() != Some(&view);
            app.full = full;
            app.area = area;
            app.view = Some(view);
            (place, repaint)
        });
        unsafe {
            if place {
                let at = desktop::to_parent(layer.parent, &full);
                let (w, h) = (full.right - full.left, full.bottom - full.top);
                SetWindowPos(board, null_mut(), at.x, at.y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            }
            layer.stack(board);
            if repaint {
                InvalidateRect(board, null(), 0);
            }
        }
        // 移动人物窗口时系统也可能回调，所以先拿出来再还回去
        let view = APP.with_borrow_mut(|app| app.view.take());
        boss::update(view.as_ref().filter(|_| settings::boss()).map(|view| (view, &full, &area, &monitor.work)));
        APP.with_borrow_mut(|app| app.view = app.view.take().or(view));
    }

    APP.with_borrow_mut(|app| {
        app.board = board;
        app.layer = layer;
    });
}

pub fn same(a: &RECT, b: &RECT) -> bool {
    (a.left, a.top, a.right, a.bottom) == (b.left, b.top, b.right, b.bottom)
}

fn create_board(parent: HWND) -> HWND {
    unsafe {
        // 先建成独立窗口再改成子窗口，跨进程时这样最稳
        let board = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            wide("BestarDockBoard").as_ptr(), wide(TITLE).as_ptr(), WS_POPUP,
            0, 0, 0, 0, null_mut(), null_mut(), GetModuleHandleW(null()), null(),
        );
        if board.is_null() {
            return board;
        }
        SetLayeredWindowAttributes(board, 0, 255, LWA_ALPHA);
        SetWindowLongPtrW(board, GWL_STYLE, (WS_CHILD | WS_CLIPSIBLINGS) as isize);
        if SetParent(board, parent).is_null() {
            DestroyWindow(board);
            return null_mut();
        }
        board
    }
}

unsafe extern "system" fn board_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_PAINT => {
            let mut paint = std::mem::zeroed();
            let dc = BeginPaint(window, &mut paint);
            let mut client = std::mem::zeroed();
            GetClientRect(window, &mut client);
            APP.with_borrow(|app| {
                if let Some(view) = &app.view {
                    draw::paint(dc, client.right, client.bottom, app.area, view);
                }
            });
            EndPaint(window, &paint);
            0
        }
        WM_ERASEBKGND => 1,
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        _ => DefWindowProcW(window, message, w, l),
    }
}

// ---- 托盘和系统通知 ----

fn tray_data(controller: HWND) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = controller;
    data.uID = 1;
    data
}

fn add_tray(controller: HWND) {
    let mut data = tray_data(controller);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    data.uCallbackMessage = WM_TRAY;
    for (to, from) in data.szTip.iter_mut().zip(wide(TITLE)) {
        *to = from;
    }
    unsafe {
        let (w, h) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        data.hIcon = LoadImageW(GetModuleHandleW(null()), 1 as _, IMAGE_ICON, w, h, LR_SHARED) as HICON;
        Shell_NotifyIconW(NIM_ADD, &data);
    }
}

/// 右键点仓库老板，打开和托盘图标一样的菜单
pub fn open_menu() {
    show_menu(CONTROLLER.load(Ordering::Relaxed) as HWND);
}

fn show_about() {
    let text = format!("{TITLE}\n\n版本 Version: {}\n作者 Author: {}", env!("CARGO_PKG_VERSION"), boss::author());
    unsafe {
        MessageBoxW(null_mut(), wide(&text).as_ptr(), wide("关于 About").as_ptr(), MB_ICONINFORMATION | MB_SETFOREGROUND);
    }
}

fn show_menu(controller: HWND) {
    let monitors = desktop::monitors();
    let current = chosen(&monitors).map(|m| m.name.clone());
    let check = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    unsafe {
        let menu = CreatePopupMenu();
        let item = |menu: HMENU, flags, id, text: &str| AppendMenuW(menu, MF_STRING | flags, id, wide(text).as_ptr());
        item(menu, 0, CMD_UPDATE, "打开操作页 Open update page");
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        if monitors.len() > 1 {
            let sub = CreatePopupMenu();
            for (i, monitor) in monitors.iter().enumerate() {
                let RECT { left, top, right, bottom } = monitor.full;
                let main = if monitor.primary { "，主屏幕 main" } else { "" };
                let text = format!("屏幕 Display {} ({}×{}{main})", i + 1, right - left, bottom - top);
                item(sub, check(Some(&monitor.name) == current.as_ref()), CMD_MONITOR + i, &text);
            }
            item(menu, MF_POPUP, sub as usize, "显示在哪个屏幕 Show on");
        }
        item(menu, check(settings::avoid_icons()), CMD_ICONS, "避开桌面图标 Keep clear of icons");
        item(menu, check(settings::autostart()), CMD_AUTOSTART, "开机自动启动 Start with Windows");
        item(menu, check(settings::boss()), CMD_BOSS, "显示仓库老板 Show the boss");
        item(menu, 0, CMD_CHECK, &format!("检查更新 Check for updates ({})", update::VERSION));
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        item(menu, 0, CMD_ABOUT, "关于 About");
        item(menu, 0, CMD_EXIT, "退出 Exit");

        let mut at = std::mem::zeroed();
        GetCursorPos(&mut at);
        SetForegroundWindow(controller); // 否则点别处菜单不会消失
        boss::pause(true);
        let command = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, 0, controller, null());
        boss::pause(false);
        DestroyMenu(menu);

        match command as usize {
            CMD_UPDATE => {
                let url = wide(&net::update_page());
                ShellExecuteW(null_mut(), wide("open").as_ptr(), url.as_ptr(), null(), null(), SW_SHOWNORMAL);
            }
            CMD_ICONS => settings::set_avoid_icons(!settings::avoid_icons()),
            CMD_AUTOSTART => settings::set_autostart(!settings::autostart()),
            CMD_BOSS => settings::set_boss(!settings::boss()),
            CMD_ABOUT => {
                show_about();
                return;
            }
            CMD_CHECK => {
                update::check_now(post_outcome);
                return;
            }
            CMD_EXIT => {
                DestroyWindow(controller);
                return;
            }
            id if id >= CMD_MONITOR => settings::set_monitor(&monitors[id - CMD_MONITOR].name),
            _ => return,
        }
    }
    refresh();
}

/// 手动检查更新后告诉用户结果
fn show_outcome(outcome: usize) {
    let text = if outcome == Outcome::Latest as usize {
        format!("已经是最新版本 {0}。\nYou have the latest version, {0}.", update::VERSION)
    } else if outcome == Outcome::ReadOnly as usize {
        "有新版本，但是不能写入程序所在的文件夹。请把 BestarDock.exe 移到别的文件夹，比如“文档”，再试一次。\n\
         A new version is available, but this folder can't be written to. Move BestarDock.exe to another folder, \
         such as Documents, and try again."
            .into()
    } else {
        "检查更新失败，请确认能访问 github.com，稍后再试。\n\
         Couldn't check for updates. Make sure github.com is reachable and try again later."
            .into()
    };
    unsafe {
        MessageBoxW(null_mut(), wide(&text).as_ptr(), wide(TITLE).as_ptr(), MB_ICONINFORMATION | MB_SETFOREGROUND);
    }
}

unsafe extern "system" fn controller_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_TIMER | WM_STATE | WM_DISPLAYCHANGE | WM_SETTINGCHANGE => refresh(),
        WM_TRAY => {
            if matches!(l as u32, WM_RBUTTONUP | WM_LBUTTONUP) {
                show_menu(window);
            }
        }
        WM_UPDATE if w == Outcome::Ready as usize => {
            DestroyWindow(window);
        }
        WM_UPDATE => show_outcome(w),
        WM_DESTROY => {
            boss::stop();
            Shell_NotifyIconW(NIM_DELETE, &tray_data(window));
            let (board, layer) = APP.with_borrow_mut(|app| (app.board, app.layer.take()));
            if IsWindow(board) != 0 {
                DestroyWindow(board);
            }
            if let Some(layer) = layer {
                // 让系统把原来的壁纸画回来
                RedrawWindow(layer.parent, null(), null_mut(), RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
            }
            PostQuitMessage(0);
        }
        _ if message == TASKBAR_CREATED.load(Ordering::Relaxed) => {
            add_tray(window);
            refresh();
        }
        _ => return DefWindowProcW(window, message, w, l),
    }
    0
}
