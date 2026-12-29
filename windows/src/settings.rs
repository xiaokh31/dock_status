//! 设置保存在注册表 HKCU\Software\BestarDock，不需要管理员权限。

use std::ptr::null_mut;

use windows_sys::Win32::System::Registry::*;

use crate::wide;

const APP: &str = r"Software\BestarDock";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "BestarDock";

fn read(key: &str, name: &str) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut bytes = size_of_val(&buffer) as u32;
    let error = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_SZ,
            null_mut(), buffer.as_mut_ptr().cast(), &mut bytes,
        )
    };
    (error == 0).then(|| String::from_utf16_lossy(&buffer[..(bytes as usize / 2).saturating_sub(1)]))
}

fn write(key: &str, name: &str, value: Option<&str>) {
    let (key, name) = (wide(key), wide(name));
    unsafe {
        match value {
            Some(value) => {
                let value = wide(value);
                let bytes = size_of_val(&value[..]) as u32;
                RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, value.as_ptr().cast(), bytes)
            }
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()),
        }
    };
}

/// 选中的屏幕。没选过就用主屏幕
pub fn monitor() -> Option<String> {
    read(APP, "Monitor")
}

pub fn set_monitor(name: &str) {
    write(APP, "Monitor", Some(name));
}

/// 避开桌面图标，默认打开
pub fn avoid_icons() -> bool {
    read(APP, "AvoidIcons").as_deref() != Some("0")
}

pub fn set_avoid_icons(on: bool) {
    write(APP, "AvoidIcons", Some(if on { "1" } else { "0" }));
}

/// 看板上的仓库老板，默认显示
pub fn boss() -> bool {
    read(APP, "Boss").as_deref() != Some("0")
}

pub fn set_boss(on: bool) {
    write(APP, "Boss", Some(if on { "1" } else { "0" }));
}

/// 自动更新，默认打开。菜单里没有这一项，需要时在注册表里设为 0
pub fn auto_update() -> bool {
    read(APP, "AutoUpdate").as_deref() != Some("0")
}

/// 启动失败、已经退回的版本，不再自动安装
pub fn skipped_version() -> Option<String> {
    read(APP, "SkipVersion")
}

pub fn skip_version(version: &str) {
    write(APP, "SkipVersion", Some(version));
}

fn command() -> String {
    let path = std::env::current_exe().unwrap_or_default();
    format!("\"{}\"", path.display())
}

pub fn autostart() -> bool {
    read(RUN, NAME).is_some_and(|value| value.eq_ignore_ascii_case(&command()))
}

pub fn set_autostart(on: bool) {
    write(RUN, NAME, on.then(command).as_deref());
}
