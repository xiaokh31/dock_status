//! 找到桌面图标后面的那一层，把看板窗口放进去。
//!
//! 给 Progman 发 0x052C 消息后，系统会把桌面图标和壁纸分成两层：
//! - 旧结构：图标窗口在一个 WorkerW 里，紧跟着的下一个 WorkerW 就是壁纸层。
//! - Windows 11 24H2 起：图标和壁纸都是 Progman 的子窗口，看板要插在两者之间，
//!   而且必须是 WS_EX_LAYERED 窗口才会显示。

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::wide;

const SPAWN_WORKER: u32 = 0x052C;
const LVM_GETITEMCOUNT: u32 = 0x1004;
const LVM_GETITEMSPACING: u32 = 0x1033;

pub struct Layer {
    pub parent: HWND,
    /// 24H2 结构下的图标窗口，看板要排在它后面
    icons: Option<HWND>,
}

fn find(parent: HWND, after: HWND, class: &str) -> HWND {
    unsafe { FindWindowExW(parent, after, wide(class).as_ptr(), null()) }
}

fn ask(window: HWND, message: u32, w: usize, l: isize) -> usize {
    let mut result = 0;
    unsafe { SendMessageTimeoutW(window, message, w, l, SMTO_ABORTIFHUNG, 1000, &mut result) };
    result
}

/// 所有桌面顶层窗口里，装着图标的那一个，以及图标窗口本身
pub fn icon_host() -> Option<(HWND, HWND)> {
    let progman = find(null_mut(), null_mut(), "Progman");
    let mut host = progman;
    while !host.is_null() {
        let icons = find(host, null_mut(), "SHELLDLL_DefView");
        if !icons.is_null() {
            return Some((host, icons));
        }
        let previous = if host == progman { null_mut() } else { host };
        host = find(null_mut(), previous, "WorkerW");
    }
    None
}

/// 是不是桌面本身的窗口
pub fn is_desktop(window: HWND) -> bool {
    let mut name = [0u16; 16];
    let length = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    matches!(String::from_utf16_lossy(&name[..length as usize]).as_str(), "Progman" | "WorkerW")
}

/// 资源管理器还没启动好时返回 None，稍后再试
pub fn layer() -> Option<Layer> {
    let progman = find(null_mut(), null_mut(), "Progman");
    if progman.is_null() {
        return None;
    }
    ask(progman, SPAWN_WORKER, 0xD, 0);
    ask(progman, SPAWN_WORKER, 0xD, 1);

    let (host, icons) = icon_host()?;
    if host != progman {
        let wallpaper = find(null_mut(), host, "WorkerW");
        return (!wallpaper.is_null()).then_some(Layer { parent: wallpaper, icons: None });
    }
    Some(Layer { parent: progman, icons: Some(icons) })
}

impl Layer {
    /// 看板必须在图标后面、系统壁纸前面
    pub fn stack(&self, board: HWND) {
        const KEEP: SET_WINDOW_POS_FLAGS = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        let Some(icons) = self.icons else { return };
        unsafe {
            if GetWindow(board, GW_HWNDPREV) != icons {
                SetWindowPos(board, icons, 0, 0, 0, 0, KEEP);
            }
            let wallpaper = find(self.parent, null_mut(), "WorkerW");
            if !wallpaper.is_null() && !GetWindow(wallpaper, GW_HWNDNEXT).is_null() {
                SetWindowPos(wallpaper, HWND_BOTTOM, 0, 0, 0, 0, KEEP);
            }
        }
    }
}

pub struct Monitor {
    /// 例如 \\.\DISPLAY1
    pub name: String,
    pub primary: bool,
    pub full: RECT,
    /// 去掉任务栏
    pub work: RECT,
}

pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> i32 {
        let list = &mut *(list as *mut Vec<Monitor>);
        let mut info: MONITORINFOEXW = std::mem::zeroed();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(monitor, (&raw mut info).cast()) != 0 {
            let end = info.szDevice.iter().position(|c| *c == 0).unwrap_or(info.szDevice.len());
            list.push(Monitor {
                name: String::from_utf16_lossy(&info.szDevice[..end]),
                primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                full: info.monitorInfo.rcMonitor,
                work: info.monitorInfo.rcWork,
            });
        }
        1
    }
    let mut list: Vec<Monitor> = Vec::new();
    unsafe { EnumDisplayMonitors(null_mut(), null(), Some(add), (&raw mut list) as LPARAM) };
    list.sort_by(|a, b| a.name.cmp(&b.name));
    list
}

/// 桌面左侧的图标占多宽（像素）。图标隐藏时是 0。按系统默认的从左到右逐列排列估算
pub fn icons_width(work: &RECT) -> i32 {
    let Some((_, view)) = icon_host() else { return 0 };
    let list = find(view, null_mut(), "SysListView32");
    if list.is_null() || unsafe { IsWindowVisible(list) } == 0 {
        return 0;
    }
    let count = ask(list, LVM_GETITEMCOUNT, 0, 0) as i32;
    let spacing = ask(list, LVM_GETITEMSPACING, 0, 0);
    let (dx, dy) = ((spacing & 0xffff) as i32, (spacing >> 16 & 0xffff) as i32);
    if count <= 0 || dx == 0 || dy == 0 {
        return 0;
    }
    let rows = ((work.bottom - work.top) / dy).max(1);
    let columns = (count + rows - 1) / rows;
    (columns * dx).min((work.right - work.left) * 2 / 5)
}

/// 屏幕坐标换成父窗口里的坐标
pub fn to_parent(parent: HWND, rect: &RECT) -> POINT {
    let mut point = POINT { x: rect.left, y: rect.top };
    unsafe { MapWindowPoints(null_mut(), parent, &mut point, 1) };
    point
}
