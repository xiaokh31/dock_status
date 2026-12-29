//! 用 GDI 画看板。版式和网页版 public/board.css 一致，长度单位 u 约等于屏幕高度的 1%。

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{COLORREF, HWND, POINT, RECT, SIZE};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

use crate::state::{Tile, View};
use crate::wide;

const INK: u32 = 0x14181d;
const WHITE: u32 = 0xffffff;
const COLORS: [(u32, u32); 3] = [(0xc92a2a, WHITE), (0xf7be16, 0x1d1600), (0x14733f, WHITE)];

/// 把字体装进本进程，不用在电脑上安装
pub fn load_fonts() {
    for font in [
        &include_bytes!("../assets/barlow-condensed-600.ttf")[..],
        &include_bytes!("../assets/barlow-condensed-700.ttf")[..],
    ] {
        let count = 0u32;
        unsafe { AddFontMemResourceEx(font.as_ptr().cast(), font.len() as u32, null(), &count) };
    }
}

#[derive(Clone, Copy)]
enum Face {
    /// 中文，微软雅黑
    Text,
    TextBold,
    /// 英文和数字，窄体
    Num,
    NumBold,
}

/// 一段文字：内容、字体、字号（像素）
type Run<'a> = (&'a str, Face, f64);

struct Canvas {
    dc: HDC,
    u: f64,
    /// 断线时格子变暗
    dim: bool,
}

fn rgb(hex: u32) -> COLORREF {
    (hex >> 16 & 0xff) | (hex & 0xff00) | (hex & 0xff) << 16
}

/// 把颜色按 45% 混进底色
fn faded(hex: u32) -> u32 {
    [16, 8, 0].iter().fold(0, |sum, shift| {
        let (c, ink) = (hex >> shift & 0xff, INK >> shift & 0xff);
        sum | ((c * 45 + ink * 55) / 100) << shift
    })
}

fn fill(dc: HDC, x: f64, y: f64, w: f64, h: f64, hex: u32) {
    let rect = RECT {
        left: x.round() as i32,
        top: y.round() as i32,
        right: (x + w).round() as i32,
        bottom: (y + h).round() as i32,
    };
    unsafe {
        SetDCBrushColor(dc, rgb(hex));
        FillRect(dc, &rect, GetStockObject(DC_BRUSH));
    }
}

impl Canvas {
    fn color(&self, hex: u32) -> u32 {
        if self.dim { faded(hex) } else { hex }
    }

    fn with_font<T>(&self, face: Face, size: f64, f: impl FnOnce() -> T) -> T {
        let (name, weight) = match face {
            Face::Text => ("Microsoft YaHei", 400),
            Face::TextBold => ("Microsoft YaHei", 700),
            // 这个字体文件本身就是半粗体，按常规字重取用，避免系统再加粗一次
            Face::Num => ("Barlow Condensed SemiBold", 400),
            Face::NumBold => ("Barlow Condensed", 700),
        };
        unsafe {
            let font = CreateFontW(
                -size.round().max(1.0) as i32, 0, 0, 0, weight, 0, 0, 0,
                DEFAULT_CHARSET as _, OUT_DEFAULT_PRECIS as _, CLIP_DEFAULT_PRECIS as _,
                ANTIALIASED_QUALITY as _, 0, wide(name).as_ptr(),
            );
            let old = SelectObject(self.dc, font);
            let result = f();
            SelectObject(self.dc, old);
            DeleteObject(font);
            result
        }
    }

    fn width(&self, &(text, face, size): &Run) -> f64 {
        let text: Vec<u16> = text.encode_utf16().collect();
        self.with_font(face, size, || unsafe {
            let mut out = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(self.dc, text.as_ptr(), text.len() as i32, &mut out);
            out.cx as f64
        })
    }

    fn total(&self, runs: &[Run], gap: f64) -> f64 {
        runs.iter().map(|run| self.width(run)).sum::<f64>() + gap * (runs.len() - 1) as f64
    }

    /// 从 x 开始画几段文字，y 是基线。返回右端的位置
    fn text(&self, mut x: f64, y: f64, runs: &[Run], gap: f64, hex: u32) -> f64 {
        for run in runs {
            let text: Vec<u16> = run.0.encode_utf16().collect();
            self.with_font(run.1, run.2, || unsafe {
                SetTextAlign(self.dc, TA_LEFT | TA_BASELINE);
                SetBkMode(self.dc, TRANSPARENT as _);
                SetTextColor(self.dc, rgb(hex));
                TextOutW(self.dc, x.round() as i32, y.round() as i32, text.as_ptr(), text.len() as i32);
            });
            x += self.width(run) + gap;
        }
        x - gap
    }

    /// 放不下就缩小字号，不截断
    fn fitted<'a>(&self, runs: Vec<Run<'a>>, room: f64) -> (Vec<Run<'a>>, f64) {
        let width = self.total(&runs, 0.0);
        if width <= room {
            return (runs, width);
        }
        let scale = (room / width).max(0.2);
        let runs: Vec<Run> = runs.into_iter().map(|(t, f, s)| (t, f, (s * scale).floor())).collect();
        let width = self.total(&runs, 0.0);
        (runs, width)
    }

    fn right_aligned(&self, right: f64, y: f64, runs: Vec<Run>, room: f64, hex: u32) {
        let (runs, width) = self.fitted(runs, room);
        self.text(right - width, y, &runs, 0.0, hex);
    }

    fn tile(&self, tile: &Tile, x: f64, y: f64, w: f64, h: f64) {
        let u = self.u;
        let (back, front) = COLORS[tile.status as usize];
        let front = self.color(front);
        fill(self.dc, x, y, w, h, self.color(back));
        let (left, right, bottom) = (x + 2.0 * u, x + w - 2.0 * u, y + h);

        let no = (tile.no.as_str(), Face::NumBold, 12.0 * u);
        self.text(left, y + 11.8 * u, &[no], 0.0, front);

        let room = right - left - self.width(&no) - 1.5 * u;
        if tile.label_en.is_empty() {
            let size = if tile.label.chars().count() <= 4 { 4.6 } else { 3.6 };
            let runs = mixed(&tile.label, Face::TextBold, size * u, Face::Num, size * u);
            self.right_aligned(right, y + 8.5 * u, runs, room, front);
        } else {
            self.right_aligned(right, y + 6.7 * u, vec![(&tile.label, Face::TextBold, 4.6 * u)], room, front);
            self.right_aligned(right, y + 11.3 * u, vec![(tile.label_en, Face::Num, 3.9 * u)], room, front);
        }

        let box_y = bottom - if tile.late { 9.1 } else { 8.4 } * u;
        match tile.container.as_deref() {
            None => {}
            Some("") => {
                let runs = [("柜号未填", Face::Text, 3.0 * u), ("No container no.", Face::Num, 3.3 * u)];
                self.text(left, box_y, &runs, 1.3 * u, front);
            }
            Some(container) => {
                let runs = mixed(container, Face::TextBold, 5.4 * u, Face::Num, 6.0 * u);
                let (runs, _) = self.fitted(runs, right - left);
                self.text(left, box_y, &runs, 0.0, front);
            }
        }

        if tile.late {
            // 超时：整行反白
            fill(self.dc, x + 1.2 * u, bottom - 7.5 * u, w - 2.4 * u, 5.9 * u, self.color(WHITE));
            let runs = [
                ("超时", Face::TextBold, 3.5 * u),
                ("Late", Face::Num, 4.375 * u),
                (tile.elapsed.as_str(), Face::Num, 4.375 * u),
            ];
            self.text(left, bottom - 3.05 * u, &runs, 1.75 * u, self.color(back));
        } else {
            self.text(left, bottom - 2.5 * u, &[(&tile.elapsed, Face::Num, 4.375 * u)], 0.0, front);
        }
    }

    fn count(&self, x: f64, y: f64, index: usize, count: usize, scale: f64) -> f64 {
        let u = self.u * scale;
        let (zh, en) = [("未动", "Waiting"), ("作业中", "In progress"), ("空闲", "Available")][index];
        fill(self.dc, x, y - 2.4 * u, 2.4 * u, 2.4 * u, COLORS[index].0);
        let count = count.to_string();
        let x = self.text(
            x + 3.4 * u, y, &[(zh, Face::Text, 3.2 * u), (en, Face::Num, 2.95 * u)], 1.2 * u, WHITE,
        );
        self.text(x + u, y, &[(&count, Face::NumBold, 4.4 * u)], 0.0, WHITE)
    }

    /// 画在屏幕外，只为了量宽度
    fn counts_width(&self, view: &View, gap: f64) -> f64 {
        let far = -100_000.0;
        let widths = (0..3).map(|i| self.count(far, far, i, view.counts[i], 1.0) - far);
        widths.sum::<f64>() + 2.0 * gap
    }

    fn board(&self, view: &View, x: f64, y: f64, w: f64, h: f64) {
        let u = self.u;
        let portrait = w < h;
        let (left, right) = (x + 2.0 * u, x + w - 2.0 * u);

        // 顶栏
        let line = y + 5.4 * u;
        self.text(
            left, line,
            &[("Dock 实时看板", Face::Text, 3.6 * u), ("Live Dock Status", Face::Num, 3.3 * u)],
            1.2 * u, WHITE,
        );
        let clock = (view.clock.as_str(), Face::Num, 4.4 * u);
        let clock_x = right - self.width(&clock);
        self.text(clock_x, line, &[clock], 0.0, WHITE);

        let gap = 3.6 * u;
        let (mut count_x, count_y) = if portrait {
            (left, line + 5.6 * u)
        } else {
            (clock_x - gap - self.counts_width(view, gap), line)
        };
        for i in 0..3 {
            count_x = self.count(count_x, count_y, i, view.counts[i], 1.0) + gap;
        }

        if !view.online {
            let first = view.tiles.is_empty();
            let (zh, en) = if first {
                ("正在连接服务器", "Connecting to the server")
            } else {
                ("连接中断，正在重连。下面的状态可能不是最新的",
                 "Connection lost, reconnecting. Statuses below may be out of date")
            };
            let top = y + if portrait { 13.6 } else { 8.2 } * u;
            fill(self.dc, left, top, right - left, 9.4 * u, WHITE);
            for (run, dy) in [((zh, Face::TextBold, 2.9 * u), 4.1), ((en, Face::Num, 3.1 * u), 7.8)] {
                self.text((left + right - self.width(&run)) / 2.0, top + dy * u, &[run], 0.0, INK);
            }
        }

        for (tile, (tx, ty, tw, th)) in view.tiles.iter().zip(grid(view, x, y, w, h, u)) {
            self.tile(tile, tx, ty, tw, th);
        }
    }
}

/// 每一格的位置和大小：左、上、宽、高
type Cell = (f64, f64, f64, f64);

/// 横屏 4×3，竖屏 2×6
fn grid(view: &View, x: f64, y: f64, w: f64, h: f64, u: f64) -> Vec<Cell> {
    let portrait = w < h;
    let top = y + if portrait { 13.6 } else { 8.2 } * u + if view.online { 0.0 } else { 10.6 * u };
    let cols = if portrait { 2 } else { 4 };
    let rows = view.tiles.len().div_ceil(cols).max(1);
    let space = 1.2 * u;
    let tile_w = (w - 4.0 * u - space * (cols - 1) as f64) / cols as f64;
    let tile_h = (y + h - 2.0 * u - top - space * (rows - 1) as f64) / rows as f64;
    let cell = |i: usize| {
        let (column, row) = ((i % cols) as f64, (i / cols) as f64);
        (x + 2.0 * u + column * (tile_w + space), top + row * (tile_h + space), tile_w, tile_h)
    };
    (0..view.tiles.len()).map(cell).collect()
}

fn unit(w: f64, h: f64) -> f64 {
    if w < h { (h * 0.005).min(w * 0.0102) } else { (h * 0.01).min(w * 0.005625) }
}

/// 长度单位 u 和每一格的位置，坐标和 area 一样
pub fn layout(area: &RECT, view: &View) -> (f64, Vec<Cell>) {
    let (w, h) = ((area.right - area.left) as f64, (area.bottom - area.top) as f64);
    let u = unit(w, h);
    (u, grid(view, area.left as f64, area.top as f64, w, h, u))
}

// ---- 仓库老板的窗口 ----

fn bubble_runs<'a>(u: f64, zh: &'a str, en: &'a str) -> [(Vec<Run<'a>>, f64); 2] {
    [
        (mixed(zh, Face::TextBold, 2.3 * u, Face::Num, 2.6 * u), 3.0 * u),
        (vec![(en, Face::Num, 2.5 * u)], 5.8 * u),
    ]
}

pub fn bubble_size(u: f64, zh: &str, en: &str) -> (i32, i32) {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let canvas = Canvas { dc, u, dim: false };
        let width = bubble_runs(u, zh, en).iter().map(|(runs, _)| canvas.total(runs, 0.0)).fold(0.0, f64::max);
        DeleteDC(dc);
        ((width + 2.6 * u).ceil() as i32, (6.9 * u).ceil() as i32)
    }
}

pub fn bubble(dc: HDC, u: f64, w: i32, h: i32, zh: &str, en: &str) {
    let border = (0.3 * u).round().max(1.0);
    fill(dc, 0.0, 0.0, w as f64, h as f64, INK);
    fill(dc, border, border, w as f64 - 2.0 * border, h as f64 - 2.0 * border, WHITE);
    let canvas = Canvas { dc, u, dim: false };
    for (runs, y) in bubble_runs(u, zh, en) {
        canvas.text(1.3 * u, y, &runs, 0.0, INK);
    }
}

/// 给分层窗口换一张图。paint 可以用 GDI 画（画完后整块都不透明），也可以直接写像素 0xAARRGGBB
pub fn layered(window: HWND, x: i32, y: i32, w: i32, h: i32, paint: impl FnOnce(HDC, &mut [u32])) {
    unsafe {
        let dc = CreateCompatibleDC(null_mut());
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..std::mem::zeroed()
        };
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() || bits.is_null() {
            DeleteDC(dc);
            return;
        }
        let old = SelectObject(dc, bitmap);
        let pixels = std::slice::from_raw_parts_mut(bits.cast::<u32>(), (w * h) as usize);
        paint(dc, pixels);
        GdiFlush();
        // GDI 不写透明度。直接写像素的图至少有一个不透明的点
        if pixels.iter().all(|pixel| pixel >> 24 == 0) {
            pixels.iter_mut().for_each(|pixel| *pixel |= 0xff00_0000);
        }
        let (at, size, from) = (POINT { x, y }, SIZE { cx: w, cy: h }, POINT { x: 0, y: 0 });
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(window, null_mut(), &at, &size, dc, &from, 0, &blend, ULW_ALPHA);
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
    }
}

/// 把中英混写的内容按字体拆开
fn mixed(text: &str, zh: Face, zh_size: f64, en: Face, en_size: f64) -> Vec<Run<'_>> {
    let mut runs = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((_, c)) = chars.next() {
        let end = chars.peek().map_or(text.len(), |next| next.0);
        if chars.peek().is_none_or(|next| next.1.is_ascii() != c.is_ascii()) {
            let (face, size) = if c.is_ascii() { (en, en_size) } else { (zh, zh_size) };
            runs.push((&text[start..end], face, size));
            start = end;
        }
    }
    runs
}

/// 画满整个窗口（width × height），看板内容只放在 area 里，避开任务栏和图标
pub fn paint(target: HDC, width: i32, height: i32, area: RECT, view: &View) {
    unsafe {
        // 先画在内存里再一次贴上去，不会闪。画完马上释放
        let dc = CreateCompatibleDC(target);
        let bitmap = CreateCompatibleBitmap(target, width, height);
        if dc.is_null() || bitmap.is_null() {
            DeleteObject(bitmap);
            DeleteDC(dc);
            return;
        }
        let old = SelectObject(dc, bitmap);
        fill(dc, 0.0, 0.0, width as f64, height as f64, INK);

        let w = (area.right - area.left) as f64;
        let h = (area.bottom - area.top) as f64;
        let canvas = Canvas { dc, u: unit(w, h), dim: !view.online };
        canvas.board(view, area.left as f64, area.top as f64, w, h);

        BitBlt(target, 0, 0, width, height, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(bitmap);
        DeleteDC(dc);
    }
}
