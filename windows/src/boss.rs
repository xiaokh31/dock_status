//! 在桌面看板上闲逛的仓库老板。像素图和台词在 public/boss.json，和网页版共用；行为和 public/boss.js 一致。
//!
//! 看板在桌面图标后面，收不到鼠标，所以人物是单独的小窗口，紧贴在桌面图标上面、其他窗口下面。
//! 他只在每格右下角的空白处停留，有空闲的 Dock 时只在那里说话，尽量不挡状态和柜号。

use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant, SystemTime};

use serde::Deserialize;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::state::{Status, View};
use crate::{desktop, draw, wide};

const WIDTH: i32 = 16;
const HEIGHT: i32 = 22;
const HEAD: i32 = 11;
/// 每秒走多少 u，u 约等于屏幕高度的 1%
const SPEED: f64 = 9.0;
const TIMER: usize = 1;
const FRAME_MS: u32 = 170;
/// 走路和探头时刷新得快一些，站着时不用
const MOVE_MS: u32 = 30;

type Lines = Vec<(String, String)>;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Art {
    colors: HashMap<String, String>,
    head: HashMap<String, Vec<String>>,
    body: HashMap<String, Vec<String>>,
    legs: HashMap<String, Vec<String>>,
    author: String,
    /// 只点名催自己仓库的 Dock
    own_docks: (u32, u32),
    lines: HashMap<String, Lines>,
}

fn load_art() -> Art {
    serde_json::from_str(include_str!("../../public/boss.json")).unwrap()
}

/// “关于”里的作者，和网页版共用
pub fn author() -> String {
    load_art().author
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    /// 没有显示
    Off,
    Idle,
    Walk,
    Drag,
    /// 躲在屏幕边上，只露出头。数字是露出几格
    Peek(Side, i32),
}

struct Spot {
    id: u32,
    status: Status,
    late: bool,
    x: f64,
    y: f64,
}

struct Boss {
    window: HWND,
    bubble: HWND,
    art: Art,
    mode: Mode,
    /// 画面里有几格、每格在哪、是什么状态
    spots: Vec<Spot>,
    online: bool,
    work: RECT,
    u: f64,
    /// 一格像素图占几个屏幕像素
    size: i32,
    /// 左上角，屏幕坐标
    x: f64,
    y: f64,
    at: usize,
    left: bool,
    path: Vec<(f64, f64)>,
    /// 下一步什么时候做
    due: Instant,
    speak: Option<Instant>,
    talking: Option<Instant>,
    ducking: bool,
    moved: Instant,
    frame: Instant,
    beat: u32,
    drawn: String,
    interval: u32,
    /// 按下鼠标的位置
    pressed: Option<POINT>,
    paused: bool,
    seed: u64,
}

thread_local! {
    static BOSS: RefCell<Option<Boss>> = const { RefCell::new(None) };
}

/// 系统可能在调用中途回调进来，那时跳过，不能重复借用
fn with<T>(f: impl FnOnce(&mut Boss) -> T) -> Option<T> {
    BOSS.with(|boss| boss.try_borrow_mut().ok()?.as_mut().map(f))
}

fn ms(value: f64) -> Duration {
    Duration::from_millis(value.max(0.0) as u64)
}

fn cursor() -> POINT {
    let mut at = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut at) };
    at
}

pub fn start() {
    let window = create("BestarDockBoss", 0);
    // 说的话不挡鼠标
    let bubble = create("BestarDockBossSays", WS_EX_TRANSPARENT);
    if window.is_null() || bubble.is_null() {
        return;
    }
    let now = Instant::now();
    let seed = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(1, |t| t.as_nanos() as u64 | 1);
    BOSS.set(Some(Boss {
        window,
        bubble,
        art: load_art(),
        mode: Mode::Off,
        spots: Vec::new(),
        online: false,
        work: RECT { left: 0, top: 0, right: 0, bottom: 0 },
        u: 0.0,
        size: 1,
        x: 0.0,
        y: 0.0,
        at: 0,
        left: false,
        path: Vec::new(),
        due: now,
        speak: None,
        talking: None,
        ducking: false,
        moved: now,
        frame: now,
        beat: 0,
        drawn: String::new(),
        interval: 0,
        pressed: None,
        paused: false,
        seed,
    }));
}

fn create(class: &str, extra: WINDOW_EX_STYLE) -> HWND {
    let class = wide(class);
    unsafe {
        let instance = GetModuleHandleW(null());
        let info = WNDCLASSW {
            lpfnWndProc: Some(boss_proc),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_HAND),
            ..std::mem::zeroed()
        };
        RegisterClassW(&info);
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | extra,
            class.as_ptr(), wide("仓库老板 The Boss").as_ptr(), WS_POPUP,
            0, 0, 0, 0, null_mut(), null_mut(), instance, null(),
        )
    }
}

/// 看板每次检查时调用，把最新的状态和格子位置告诉他。None 表示不显示
pub fn update(scene: Option<(&View, &RECT, &RECT, &RECT)>) {
    with(|boss| {
        let Some((view, full, area, work)) = scene.filter(|scene| !scene.0.tiles.is_empty()) else {
            boss.leave();
            return;
        };
        let (u, tiles) = draw::layout(area, view);
        let size = (u * 0.4).round().max(1.0) as i32;
        let spots: Vec<Spot> = view.tiles.iter().zip(tiles).map(|(tile, (x, y, w, h))| Spot {
            id: tile.no.parse().unwrap_or(0),
            status: tile.status,
            late: tile.late,
            x: full.left as f64 + x + w - u - (WIDTH * size) as f64,
            y: full.top as f64 + y + h - 0.5 * u - (HEIGHT * size) as f64,
        }).collect();
        let place = |spots: &[Spot]| spots.iter().map(|s| (s.x as i32, s.y as i32)).collect::<Vec<_>>();
        let moved = place(&spots) != place(&boss.spots) || boss.size != size || !crate::same(&boss.work, work);
        boss.spots = spots;
        boss.online = view.online;
        boss.work = *work;
        (boss.u, boss.size) = (u, size);
        if boss.mode == Mode::Off || moved {
            boss.settle();
        } else if boss.mode == Mode::Idle && !boss.may_talk() {
            boss.quiet();
        }
    });
}

/// 菜单打开时站着不动
pub fn pause(on: bool) {
    with(|boss| boss.paused = on);
}

pub fn stop() {
    if let Some(boss) = BOSS.with(|boss| boss.try_borrow_mut().ok().and_then(|mut boss| boss.take())) {
        unsafe {
            DestroyWindow(boss.bubble);
            DestroyWindow(boss.window);
        }
    }
}

impl Boss {
    fn random(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        (self.seed >> 11) as f64 / (1u64 << 53) as f64
    }

    fn pick(&mut self, count: usize) -> usize {
        ((self.random() * count as f64) as usize).min(count - 1)
    }

    fn wait(&mut self, from: f64, to: f64) {
        let time = from + self.random() * (to - from);
        self.due = Instant::now() + ms(time);
    }

    fn tick_every(&mut self, interval: u32) {
        if self.interval != interval {
            self.interval = interval;
            unsafe { SetTimer(self.window, TIMER, interval, None) };
        }
    }

    // ---- 画面 ----

    fn pose(&self) -> [&'static str; 3] {
        let beat = self.beat;
        let blink = beat % 23 == 0;
        let head = if self.talking.is_some() && beat % 2 == 1 {
            "talk"
        } else if blink {
            "blink"
        } else {
            "normal"
        };
        match self.mode {
            Mode::Peek(..) if self.talking.is_none() && !blink && beat % 40 < 20 => ["look", "", ""],
            Mode::Peek(..) => [head, "", ""],
            Mode::Drag => [if beat % 2 == 1 { "talk" } else { "normal" }, "held", "dangle"],
            Mode::Walk => [head, "normal", ["step1", "stand", "step2", "stand"][beat as usize % 4]],
            _ => [head, "crossed", "stand"],
        }
    }

    /// 现在的窗口大小
    fn extent(&self) -> (i32, i32) {
        let (w, h) = match self.mode {
            Mode::Peek(Side::Left | Side::Right, shown) => (shown, WIDTH),
            Mode::Peek(_, shown) => (WIDTH, shown),
            _ => (WIDTH, HEIGHT),
        };
        (w * self.size, h * self.size)
    }

    /// 偷看时紧贴屏幕边缘，露出多少就画多少，不会跑到旁边的屏幕上
    fn corner(&self) -> (i32, i32) {
        let (w, h) = self.extent();
        let (x, y) = (self.x.round() as i32, self.y.round() as i32);
        match self.mode {
            Mode::Peek(Side::Left, _) => (self.work.left, y),
            Mode::Peek(Side::Right, _) => (self.work.right - w, y),
            Mode::Peek(Side::Top, _) => (x, self.work.top),
            Mode::Peek(Side::Bottom, _) => (x, self.work.bottom - h),
            _ => (x, y),
        }
    }

    fn draw(&mut self) {
        let pose = self.pose();
        let (w, h) = self.extent();
        let (x, y) = self.corner();
        let key = format!("{pose:?}{w}x{h}{}", self.left);
        if w == 0 || h == 0 {
            self.drawn.clear();
            unsafe { ShowWindow(self.window, SW_HIDE) };
            return;
        }
        if key == self.drawn {
            unsafe { SetWindowPos(self.window, null_mut(), x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE) };
            return;
        }
        let art = &self.art;
        let rows: Vec<&[u8]> = [(&art.head, pose[0]), (&art.body, pose[1]), (&art.legs, pose[2])]
            .iter()
            .filter_map(|(part, name)| part.get(*name))
            .flatten()
            .map(|row| row.as_bytes())
            .collect();
        let palette: HashMap<u8, u32> = art.colors.iter().map(|(letter, color)| {
            (letter.as_bytes()[0], 0xff00_0000 | u32::from_str_radix(&color[1..], 16).unwrap_or(0))
        }).collect();
        let (size, mode, left) = (self.size, self.mode, self.left);
        draw::layered(self.window, x, y, w, h, |_, pixels| {
            for (i, pixel) in pixels.iter_mut().enumerate() {
                let (px, py) = (i as i32 % w / size, i as i32 / w / size);
                let (shown_w, shown_h) = (w / size, h / size);
                // 偷看时头顶朝向屏幕里面
                let (column, row) = match mode {
                    Mode::Peek(Side::Left, _) => (py, shown_w - 1 - px),
                    Mode::Peek(Side::Right, _) => (py, px),
                    Mode::Peek(Side::Top, _) => (px, shown_h - 1 - py),
                    _ => (px, py),
                };
                let column = if left { WIDTH - 1 - column } else { column };
                *pixel = palette.get(&rows[row as usize][column as usize]).copied().unwrap_or(0);
            }
        });
        if self.drawn.is_empty() {
            unsafe { ShowWindow(self.window, SW_SHOWNOACTIVATE) };
            self.keep_below();
        }
        self.drawn = key;
    }

    /// 保持在桌面图标上面、其他窗口下面。按 Win+D 显示桌面时，桌面会升到上面，要跟着上去
    fn keep_below(&self) {
        if self.mode == Mode::Drag || self.drawn_hidden() {
            return;
        }
        let Some(host) = desktop::icon_host().map(|found| found.0) else { return };
        unsafe {
            let mut above = GetWindow(host, GW_HWNDPREV);
            while !above.is_null() && above != self.window && (above == self.bubble || IsWindowVisible(above) == 0) {
                above = GetWindow(above, GW_HWNDPREV);
            }
            if above != self.window {
                const KEEP: SET_WINDOW_POS_FLAGS = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
                SetWindowPos(self.window, GetWindow(host, GW_HWNDPREV), 0, 0, 0, 0, KEEP);
                SetWindowPos(self.bubble, GetWindow(self.window, GW_HWNDPREV), 0, 0, 0, 0, KEEP);
            }
        }
    }

    fn drawn_hidden(&self) -> bool {
        unsafe { IsWindowVisible(self.window) == 0 }
    }

    // ---- 说话 ----

    fn quiet(&mut self) {
        self.speak = None;
        if self.talking.take().is_some() {
            unsafe { ShowWindow(self.bubble, SW_HIDE) };
        }
    }

    fn say(&mut self, (zh, en): (String, String), time: f64) {
        let u = self.u;
        let (w, h) = draw::bubble_size(u, &zh, &en);
        let ((bw, bh), (bx, by)) = (self.extent(), self.corner());
        let gap = (0.4 * u) as i32;
        let work = self.work;
        let (x, y) = match self.mode {
            Mode::Peek(Side::Left, _) => (bx + bw + gap, by + (bh - h) / 2),
            Mode::Peek(Side::Right, _) => (bx - w - gap, by + (bh - h) / 2),
            Mode::Peek(Side::Top, _) => (bx + bw - w, by + bh + gap),
            _ => (bx + bw - w, by - h - gap),
        };
        let y = if y < work.top { by + bh + gap } else { y };
        let x = x.min(work.right - w - gap).max(work.left + gap);
        let y = y.min(work.bottom - h - gap).max(work.top + gap);
        draw::layered(self.bubble, x, y, w, h, |dc, _| draw::bubble(dc, u, w, h, &zh, &en));
        unsafe {
            let above = GetWindow(self.window, GW_HWNDPREV);
            if above != self.bubble {
                SetWindowPos(self.bubble, above, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
            ShowWindow(self.bubble, SW_SHOWNOACTIVATE);
        }
        self.speak = None;
        self.talking = Some(Instant::now() + ms(time));
    }

    fn line(&mut self, kind: &str) -> (String, String) {
        let index = self.pick(self.art.lines[kind].len());
        self.art.lines[kind][index].clone()
    }

    /// 大多是随口唠叨，有时点名催没动的柜子
    fn mutter(&mut self) {
        let (first, last) = self.art.own_docks;
        let kind = self.random();
        let late = kind < 0.25;
        let docks: Vec<u32> = self.spots.iter()
            .filter(|s| self.online && s.status == Status::Red && s.late == late && (first..=last).contains(&s.id))
            .map(|s| s.id)
            .collect();
        let line = if kind < 0.5 && !docks.is_empty() {
            let id = docks[self.pick(docks.len())].to_string();
            let (zh, en) = self.line(if late { "late" } else { "red" });
            (zh.replace("{n}", &id), en.replace("{n}", &id))
        } else {
            self.line("work")
        };
        self.say(line, 5000.0);
    }

    /// 有空闲的格子时，只在空闲的格子里说话
    fn may_talk(&self) -> bool {
        self.spots[self.at].status == Status::Green || self.spots.iter().all(|s| s.status != Status::Green)
    }

    // ---- 闲逛 ----

    /// 刚出现，或者屏幕、格子的位置变了：直接站到一个格子里
    fn settle(&mut self) {
        match self.mode {
            Mode::Drag => return,
            Mode::Peek(side, _) => {
                self.quiet();
                self.hide(side);
                return;
            }
            Mode::Off => {
                let green: Vec<usize> = (0..self.spots.len()).filter(|i| self.spots[*i].status == Status::Green).collect();
                self.at = if green.is_empty() { 0 } else { green[self.pick(green.len())] };
            }
            _ => {}
        }
        self.quiet();
        self.path.clear();
        self.at = self.at.min(self.spots.len() - 1);
        (self.x, self.y) = (self.spots[self.at].x, self.spots[self.at].y);
        self.rest();
        self.drawn.clear();
        self.draw();
    }

    fn leave(&mut self) {
        if self.mode == Mode::Off {
            return;
        }
        self.quiet();
        self.mode = Mode::Off;
        self.drawn.clear();
        self.pressed = None;
        self.interval = 0;
        unsafe {
            KillTimer(self.window, TIMER);
            ShowWindow(self.window, SW_HIDE);
        }
    }

    fn rest(&mut self) {
        self.mode = Mode::Idle;
        self.tick_every(FRAME_MS);
        if self.may_talk() && self.random() < 0.7 {
            self.speak = Some(Instant::now() + ms(1200.0));
            self.wait(8000.0, 15000.0);
        } else {
            self.wait(2500.0, 5000.0);
        }
    }

    fn walk(&mut self, path: Vec<(f64, f64)>) {
        self.path = path;
        self.mode = Mode::Walk;
        self.moved = Instant::now();
        self.tick_every(MOVE_MS);
    }

    fn wander(&mut self) {
        self.quiet();
        let (x, y) = (self.spots[self.at].x, self.spots[self.at].y);
        let mut near = Vec::new();
        for (index, spot) in self.spots.iter().enumerate() {
            // 不走太远，更爱去空闲的格子
            if index != self.at && (spot.x - x).abs() + (spot.y - y).abs() <= 110.0 * self.u {
                near.extend(std::iter::repeat_n(index, if spot.status == Status::Green { 4 } else { 1 }));
            }
        }
        if near.is_empty() {
            self.rest();
            return;
        }
        self.at = near[self.pick(near.len())];
        let to = (self.spots[self.at].x, self.spots[self.at].y);
        // 只横着走或竖着走，竖着走时贴着格子右侧
        let corner = if self.random() < 0.5 { (to.0, y) } else { (x, to.1) };
        self.walk(vec![corner, to]);
    }

    fn go_back(&mut self) {
        let away = |s: &Spot| (s.x - self.x).abs() + (s.y - self.y).abs();
        self.at = (0..self.spots.len())
            .min_by(|a, b| away(&self.spots[*a]).total_cmp(&away(&self.spots[*b])))
            .unwrap_or(0);
        self.walk(vec![(self.spots[self.at].x, self.spots[self.at].y)]);
    }

    fn step(&mut self) {
        let mut left = SPEED * self.u * self.moved.elapsed().as_secs_f64().min(0.2);
        self.moved = Instant::now();
        while let Some(&(x, y)) = self.path.first() {
            let (dx, dy) = (x - self.x, y - self.y);
            let distance = dx.hypot(dy);
            if dx.abs() > 1.0 {
                self.left = dx < 0.0;
            }
            if distance > left {
                self.x += dx / distance * left;
                self.y += dy / distance * left;
                return;
            }
            left -= distance;
            (self.x, self.y) = (x, y);
            self.path.remove(0);
        }
        self.rest();
    }

    // ---- 躲在边上偷看 ----

    /// 先完全躲起来，再慢慢探头
    fn hide(&mut self, side: Side) {
        self.mode = Mode::Peek(side, 0);
        let lying = matches!(side, Side::Left | Side::Right);
        let (w, h) = if lying { (0, WIDTH * self.size) } else { (WIDTH * self.size, 0) };
        self.x = self.x.min((self.work.right - w) as f64).max(self.work.left as f64);
        self.y = self.y.min((self.work.bottom - h) as f64).max(self.work.top as f64);
        self.ducking = false;
        self.wait(700.0, 700.0);
        self.tick_every(MOVE_MS);
    }

    fn peek(&mut self, side: Side, shown: i32, now: Instant) {
        if now < self.due {
            return;
        }
        if self.ducking {
            if shown == 0 {
                self.hide(side);
            } else {
                self.quiet();
                self.mode = Mode::Peek(side, shown - 1);
                self.tick_every(MOVE_MS);
            }
        } else if shown < HEAD {
            self.mode = Mode::Peek(side, shown + 1);
            self.wait(70.0, 70.0);
        } else {
            self.ducking = true;
            self.tick_every(FRAME_MS);
            self.wait(25000.0, 50000.0);
            if self.random() < 0.6 {
                self.speak = Some(now + ms(300.0));
            }
        }
    }

    /// 拖到了哪条边上
    fn edge(&self) -> Option<Side> {
        let (x, y) = (self.x as i32, self.y as i32);
        let (gap, side) = [
            (x - self.work.left, Side::Left),
            (self.work.right - x - WIDTH * self.size, Side::Right),
            (y - self.work.top, Side::Top),
            (self.work.bottom - y - HEIGHT * self.size, Side::Bottom),
        ].into_iter().min_by_key(|(gap, _)| *gap)?;
        (gap as f64 <= 0.4 * self.u).then_some(side)
    }

    // ---- 定时和鼠标 ----

    fn tick(&mut self) {
        if self.mode == Mode::Off {
            return;
        }
        let now = Instant::now();
        if now >= self.frame {
            self.frame = now + ms(FRAME_MS as f64 - 10.0);
            self.beat = self.beat.wrapping_add(1);
            if self.beat % 3 == 0 {
                self.keep_below();
            }
        }
        if self.talking.is_some_and(|until| now >= until) {
            self.quiet();
        }
        if self.paused || self.pressed.is_some() {
            self.moved = now;
        } else {
            if self.speak.is_some_and(|time| now >= time) {
                self.speak = None;
                if covered(&self.work) {
                    // 桌面被挡住，说了也看不见
                } else if self.mode == Mode::Idle {
                    if self.may_talk() {
                        self.mutter();
                    }
                } else {
                    let line = self.line("peek");
                    self.say(line, 3500.0);
                }
            }
            match self.mode {
                Mode::Walk => self.step(),
                Mode::Peek(side, shown) => self.peek(side, shown, now),
                Mode::Idle if now >= self.due => {
                    if self.path.pop().is_some() {
                        // 刚被放下，走回最近的格子
                        self.quiet();
                        self.go_back();
                    } else if covered(&self.work) {
                        // 有窗口铺满屏幕时原地待着，不占用电脑
                        self.wait(5000.0, 5000.0);
                    } else {
                        self.wander();
                    }
                }
                _ => {}
            }
        }
        self.draw();
    }

    fn drag(&mut self) {
        let Some(start) = self.pressed else { return };
        let at = cursor();
        if self.mode != Mode::Drag {
            if (at.x - start.x).abs() + (at.y - start.y).abs() < 6 {
                return;
            }
            self.quiet();
            self.path.clear();
            self.mode = Mode::Drag;
            self.tick_every(FRAME_MS);
            unsafe { SetWindowPos(self.window, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        }
        // 拎着头发
        self.x = (at.x - 7 * self.size) as f64;
        self.y = (at.y - 3 * self.size) as f64;
        self.draw();
    }

    fn drop(&mut self) {
        if self.pressed.take().is_none() {
            return;
        }
        if self.mode != Mode::Drag {
            // 只是点了一下
            match self.mode {
                Mode::Idle => self.mutter(),
                Mode::Peek(_, HEAD) => {
                    let line = self.line("peek");
                    self.say(line, 3500.0);
                }
                _ => {}
            }
            return;
        }
        let edge = self.edge();
        self.mode = Mode::Idle;
        unsafe { SetWindowPos(self.window, HWND_NOTOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
        self.keep_below();
        match edge {
            Some(side) => self.hide(side),
            None => {
                self.path = vec![(self.x, self.y)];
                self.wait(2000.0, 2000.0);
                let line = self.line("held");
                self.say(line, 2000.0);
            }
        }
        self.draw();
    }
}

/// 有没有别的窗口铺满这块屏幕
fn covered(work: &RECT) -> bool {
    unsafe {
        let front = GetForegroundWindow();
        if front.is_null() || desktop::is_desktop(front) {
            return false;
        }
        let mut rect = std::mem::zeroed();
        GetWindowRect(front, &mut rect);
        rect.left <= work.left && rect.top <= work.top && rect.right >= work.right && rect.bottom >= work.bottom
    }
}

unsafe extern "system" fn boss_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_TIMER => {
            with(|boss| boss.tick());
        }
        WM_LBUTTONDOWN => {
            with(|boss| boss.pressed = Some(cursor()));
            SetCapture(window);
        }
        WM_MOUSEMOVE => {
            with(|boss| boss.drag());
        }
        WM_LBUTTONUP => {
            with(|boss| boss.drop());
            ReleaseCapture();
        }
        // 拖到一半被系统打断
        WM_CAPTURECHANGED => {
            with(|boss| boss.drop());
        }
        WM_RBUTTONUP => crate::open_menu(),
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        _ => return DefWindowProcW(window, message, w, l),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_is_complete() {
        let art = load_art();
        for (part, names, height) in [
            (&art.head, &["normal", "blink", "talk", "look"][..], HEAD),
            (&art.body, &["normal", "crossed", "held"][..], 7),
            (&art.legs, &["stand", "step1", "step2", "dangle"][..], HEIGHT - HEAD - 7),
        ] {
            for name in names {
                let rows = &part[*name];
                assert_eq!(rows.len() as i32, height, "{name}");
                for row in rows {
                    assert_eq!(row.len() as i32, WIDTH, "{name} {row}");
                    assert!(row.chars().all(|c| c == '.' || art.colors.contains_key(&c.to_string())), "{name} {row}");
                }
            }
        }
        for kind in ["work", "red", "late", "held", "peek"] {
            assert!(!art.lines[kind].is_empty());
            assert!(art.lines[kind].iter().all(|(zh, en)| !zh.is_empty() && en.is_ascii() && !en.is_empty()));
        }
    }
}
