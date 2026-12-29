# Dock 看板 Windows 桌面壁纸版

一个 exe，用 Rust 编写。看板显示在桌面图标后面，不挡窗口，也不接收鼠标点击。内容和网页版看板相同，状态一变马上更新。

使用方法见 [RELEASE.md](RELEASE.md)，下载在仓库的 Releases 页面。

- 看板地址写死为 `https://dock.bestarcca.cc`，在 `src/net.rs` 开头的 `SERVER`。
- 不改动系统原来的壁纸，退出后就恢复。
- 设置保存在注册表 `HKCU\Software\BestarDock`，不需要管理员权限。
- 断网时画面变暗并提示，恢复后自动重连。
- 只有内容变化时才重画。
- 仓库老板在 `src/boss.rs`，像素图和台词在 `public/boss.json`，和网页版共用，编译时打包进 exe。改了台词要发布新版本才会生效。
- 自动更新：启动后和每小时查一次本仓库的 GitHub Releases，有新的正式版就下载、核对 SHA-256、替换并重启。新版一启动就出错时会退回旧版，不再自动装那一版。预览版和安卓版不会被装上。把注册表 `HKCU\Software\BestarDock` 的 `AutoUpdate` 设为字符串 `0` 可以关掉。

看板上的文字、颜色和版式写在这里的代码里，不是从网页读取的。改了 `public/` 里看板的文字或样式，这里也要一起改：文字在 `src/state.rs`，画面在 `src/draw.rs`。

## 编译

需要 [Rust](https://rustup.rs)。

```sh
cargo test
cargo build --release      # target/release/BestarDock.exe
```

连本地测试服务器：编译时设置环境变量 `DOCK_SERVER=http://localhost:8787`。

## 发布新版本

1. 改 `Cargo.toml` 的 `version`，以及 `assets/app.rc` 里的版本号。
2. 合并到 `main`。GitHub Actions 会编译、在真实的 Windows 桌面上测试，然后自动发布 Release。已经在用的电脑会在一小时左右自动装上。

## 结构

- `src/main.rs`：窗口、托盘菜单、定时检查
- `src/boss.rs`：在看板上闲逛的仓库老板，可以拖动、右键打开菜单
- `src/desktop.rs`：找到桌面图标后面的那一层，兼容 Windows 11 24H2 前后的两种结构
- `src/draw.rs`：用 GDI 画看板
- `src/net.rs`：WebSocket 实时连接（系统自带的 WinHTTP）
- `src/state.rs`：状态和文字
- `src/update.rs`：自动更新
