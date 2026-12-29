//! 自动更新：定时查 GitHub Releases，有新的正式版就下载、核对 SHA-256、换掉自己再重启。
//! 新版一启动就出错时，换回旧版，并且不再自动装那一版。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use serde::Deserialize;
use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};

use crate::{net, settings};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// 只有编译时设置 UPDATE_URL 才会换，用来测试
const RELEASES: &str = match option_env!("UPDATE_URL") {
    Some(url) => url,
    None => "https://api.github.com/repos/xiaokh31/dock_status/releases?per_page=50",
};
/// 预览版的版本号和正式版相同，正式版发布后也要换过去
const PREVIEW: bool = matches!(option_env!("BESTAR_PREVIEW"), Some("true"));

const FIRST: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(60 * 60);
/// 新版启动后观察这么久，没有出错退出就算成功
const WATCH_SECONDS: u32 = 20;

const MAX_LIST: usize = 8 << 20;
const MAX_EXE: usize = 64 << 20;

#[derive(Clone, Copy, PartialEq)]
pub enum Outcome {
    Latest = 1,
    /// 新版已经换好，等待重启
    Ready,
    /// 连不上 GitHub，或者下载的文件不对
    Failed,
    /// 程序所在的文件夹不能写
    ReadOnly,
}

/// 换好以后，记下程序位置和新版本号，重启时用
static INSTALLED: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);
static BUSY: Mutex<()> = Mutex::new(());

/// 启动后先查一次，以后每小时一次。换好新版时调用 ready
pub fn start(ready: fn()) {
    net::spawn(move || {
        thread::sleep(FIRST);
        loop {
            // 上次更新留下的旧文件。刚更新完时旧程序还在运行，要等它退出才能删
            if let Ok(exe) = std::env::current_exe() {
                let _ = fs::remove_file(beside(&exe, "old"));
            }
            if settings::auto_update() && update(false) == Outcome::Ready {
                ready();
                return;
            }
            thread::sleep(EVERY);
        }
    });
}

/// 菜单里点了检查更新
pub fn check_now(done: fn(Outcome)) {
    net::spawn(move || done(update(true)));
}

fn update(manual: bool) -> Outcome {
    let _busy = BUSY.lock().unwrap_or_else(|e| e.into_inner());
    if installed().is_some() {
        return Outcome::Ready;
    }
    let Some(releases) = net::get(RELEASES, MAX_LIST).and_then(|body| serde_json::from_slice::<Vec<Release>>(&body).ok())
    else {
        return Outcome::Failed;
    };
    let Some(found) = newest(&releases, VERSION, PREVIEW) else { return Outcome::Latest };
    if !manual && settings::skipped_version().as_deref() == Some(&found.version) {
        return Outcome::Latest;
    }
    let Some(body) = net::get(found.url, MAX_EXE) else { return Outcome::Failed };
    if sha256(&body).as_deref() != Some(found.sha256) {
        return Outcome::Failed;
    }
    let Ok(exe) = std::env::current_exe() else { return Outcome::Failed };
    if swap(&exe, &body).is_err() {
        return Outcome::ReadOnly;
    }
    *INSTALLED.lock().unwrap_or_else(|e| e.into_inner()) = Some((exe, found.version));
    Outcome::Ready
}

fn installed() -> Option<(PathBuf, String)> {
    INSTALLED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// BestarDock.exe -> BestarDock.exe.old
fn beside(exe: &Path, suffix: &str) -> PathBuf {
    let mut name = exe.as_os_str().to_owned();
    name.push(".");
    name.push(suffix);
    name.into()
}

/// 运行中的 exe 不能覆盖，但可以改名
fn swap(exe: &Path, body: &[u8]) -> std::io::Result<()> {
    let (new, old) = (beside(exe, "new"), beside(exe, "old"));
    let result = fs::write(&new, body).and_then(|_| fs::rename(exe, &old)).and_then(|_| {
        fs::rename(&new, exe).inspect_err(|_| {
            let _ = fs::rename(&old, exe);
        })
    });
    if result.is_err() {
        let _ = fs::remove_file(&new);
    }
    result
}

/// 窗口都关掉以后调用。没有换新版就什么也不做
pub fn restart() {
    let Some((exe, version)) = installed() else { return };
    let failed = match Command::new(&exe).spawn() {
        Err(_) => true,
        Ok(mut child) => (0..WATCH_SECONDS)
            .find_map(|_| {
                thread::sleep(Duration::from_secs(1));
                child.try_wait().ok().flatten()
            })
            .is_some_and(|status| !status.success()),
    };
    if !failed {
        return;
    }
    settings::skip_version(&version);
    // 刚退出的文件可能还被杀毒软件占用，多试几次
    for _ in 0..20 {
        if fs::rename(beside(&exe, "old"), &exe).is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(500));
    }
    let _ = Command::new(&exe).spawn();
}

fn sha256(data: &[u8]) -> Option<String> {
    let mut hash = [0u8; 32];
    let status = unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE, std::ptr::null(), 0,
            data.as_ptr(), data.len() as u32, hash.as_mut_ptr(), hash.len() as u32,
        )
    };
    (status == 0).then(|| hash.iter().map(|b| format!("{b:02x}")).collect())
}

// ---- 从 Release 列表里挑版本 ----

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    digest: Option<String>,
}

struct Found<'a> {
    version: String,
    url: &'a str,
    sha256: &'a str,
}

fn parse(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let parsed = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(parsed)
}

/// 仓库里还有安卓版和预览版，只看 Windows 正式版
fn newest<'a>(releases: &'a [Release], current: &str, preview: bool) -> Option<Found<'a>> {
    let current = parse(current)?;
    releases
        .iter()
        .filter(|release| !release.draft && !release.prerelease)
        .filter_map(|release| {
            let version = release.tag_name.strip_prefix("windows-v")?;
            let number = parse(version)?;
            let asset = release.assets.iter().find(|asset| asset.name == "BestarDock.exe")?;
            let sha256 = asset.digest.as_deref()?.strip_prefix("sha256:")?;
            Some((number, Found { version: version.into(), url: &asset.browser_download_url, sha256 }))
        })
        .filter(|(number, _)| *number > current || (preview && *number == current))
        .max_by_key(|(number, _)| *number)
        .map(|(_, found)| found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn releases() -> Vec<Release> {
        let one = |tag: &str, prerelease: bool, file: &str, digest: &str| {
            format!(
                r#"{{"tag_name":"{tag}","draft":false,"prerelease":{prerelease},"id":1,
                "assets":[{{"name":"{file}","browser_download_url":"https://x/{tag}","digest":{digest},"size":1}}]}}"#
            )
        };
        let list = [
            one("android-v9.0.0", false, "BestarDock.apk", r#""sha256:aa""#),
            one("windows-v3.0.0-preview", true, "BestarDock.exe", r#""sha256:bb""#),
            one("windows-v1.9.0", false, "BestarDock.exe", r#""sha256:cc""#),
            one("windows-v1.10.0", false, "BestarDock.exe", r#""sha256:dd""#),
            one("windows-v2.0.0", false, "BestarDock.exe", "null"),
        ];
        serde_json::from_str(&format!("[{}]", list.join(","))).unwrap()
    }

    #[test]
    fn picks_newest_windows_release() {
        let releases = releases();
        let found = newest(&releases, "1.1.0", false).unwrap();
        assert_eq!((found.version.as_str(), found.url, found.sha256), ("1.10.0", "https://x/windows-v1.10.0", "dd"));
    }

    #[test]
    fn same_version_only_replaces_preview() {
        let releases = releases();
        assert!(newest(&releases, "1.10.0", false).is_none());
        assert!(newest(&releases, "1.10.0", true).is_some());
        assert!(newest(&releases, "1.11.0", true).is_none());
    }

    #[test]
    fn hashes() {
        assert_eq!(sha256(b"abc").unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
