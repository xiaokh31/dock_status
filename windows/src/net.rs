//! 和服务器的实时连接。用系统自带的 WinHTTP，自动使用系统的代理和证书设置。

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use windows_sys::Win32::Networking::WinHttp::*;

use crate::state::State;
use crate::wide;

const PING: Duration = Duration::from_secs(25);
const SILENT: Duration = Duration::from_secs(60);
const MAX_MESSAGE: usize = 1 << 20;

/// 看板地址写死。只有编译时设置 DOCK_SERVER 才会换，用来连本地测试服务器
const SERVER: &str = match option_env!("DOCK_SERVER") {
    Some(server) => server,
    None => "https://dock.bestarcca.cc",
};

pub struct Shared {
    pub state: Option<State>,
    /// 收到 state 的时刻。计时以服务器时间为准，不受本机时钟影响
    pub received: Option<Instant>,
    pub online: bool,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { state: None, received: None, online: false });

/// 当前的 WebSocket。心跳线程和接收线程谁先取走，谁负责关闭
struct Socket {
    /// 第几个接收线程。心跳线程换掉卡住的接收线程时加一，旧线程发现后自己退出
    generation: u32,
    handle: Option<usize>,
    heard: Option<Instant>,
}

static SOCKET: Mutex<Socket> = Mutex::new(Socket { generation: 0, handle: None, heard: None });

fn lock<T>(mutex: &'static Mutex<T>) -> MutexGuard<'static, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn shared() -> MutexGuard<'static, Shared> {
    lock(&SHARED)
}

pub fn update_page() -> String {
    format!("{SERVER}/update")
}

/// 有新状态，或者连接断开、恢复时调用 notify
pub fn start(notify: fn()) {
    spawn(move || loop_connect(0, notify));
    spawn(move || heartbeat(notify));
}

pub fn spawn(f: impl FnOnce() + Send + 'static) {
    thread::Builder::new().stack_size(256 * 1024).spawn(f).expect("thread");
}

fn set_offline(notify: fn()) {
    if std::mem::replace(&mut shared().online, false) {
        notify();
    }
}

fn loop_connect(generation: u32, notify: fn()) {
    let mut retry = 0u32;
    loop {
        if run(generation, notify) {
            retry = 0;
        }
        if lock(&SOCKET).generation != generation {
            return;
        }
        set_offline(notify);
        // 1、2、4 秒到最多 30 秒，加一点随机，避免所有屏幕同时重连
        let base = (1000u64 << retry.min(5)).min(30_000);
        let jitter = Instant::now().elapsed().subsec_nanos() as u64 ^ std::process::id() as u64;
        thread::sleep(Duration::from_millis(base * (70 + jitter % 60) / 100));
        retry += 1;
    }
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Option<Handle> {
        (!raw.is_null()).then_some(Handle(raw))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// 连接并一直接收，直到断开。返回这次有没有收到过状态
fn run(generation: u32, notify: fn()) -> bool {
    // 会话和连接要保留到 WebSocket 用完
    let Some((_session, _connection, socket)) = open() else { return false };
    *lock(&SOCKET) = Socket { generation, handle: Some(socket as usize), heard: Some(Instant::now()) };

    let mut got_state = false;
    let mut message = Vec::new();
    let mut buffer = [0u8; 4096];
    loop {
        let (mut read, mut kind) = (0u32, 0);
        let error = unsafe {
            WinHttpWebSocketReceive(socket, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut read, &mut kind)
        };
        if error != 0 || kind == WINHTTP_WEB_SOCKET_CLOSE_BUFFER_TYPE || message.len() > MAX_MESSAGE {
            break;
        }
        {
            let mut current = lock(&SOCKET);
            if current.generation != generation {
                return got_state; // 已经被换掉，连接也已经关闭
            }
            current.heard = Some(Instant::now());
        }
        message.extend_from_slice(&buffer[..read as usize]);
        if kind != WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE {
            continue; // 消息还没收完
        }
        if message != b"pong" {
            if let Ok(state) = serde_json::from_slice::<State>(&message) {
                let mut shared = shared();
                shared.state = Some(state);
                shared.received = Some(Instant::now());
                shared.online = true;
                drop(shared);
                got_state = true;
                notify();
            }
        }
        message.clear();
    }

    let mut current = lock(&SOCKET);
    if current.generation == generation {
        current.close();
    }
    got_state
}

impl Socket {
    fn close(&mut self) {
        if let Some(handle) = self.handle.take() {
            unsafe { WinHttpCloseHandle(handle as *mut c_void) };
        }
    }
}

/// 准备一个 GET 请求，还没有发送。返回请求、连接、会话
fn request(url: &str) -> Option<(Handle, Handle, Handle)> {
    let (secure, rest) = match url.split_once("://")? {
        ("https", rest) => (true, rest),
        (_, rest) => (false, rest),
    };
    let (address, path) = rest.split_at(rest.find('/')?);
    let (host, port) = match address.split_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (address, if secure { 443 } else { 80 }),
    };
    unsafe {
        let session = Handle::new(WinHttpOpen(
            wide("BestarDock").as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, SILENT.as_millis() as i32);
        let connection = Handle::new(WinHttpConnect(session.0, wide(host).as_ptr(), port, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            wide("GET").as_ptr(),
            wide(path).as_ptr(),
            null(),
            null(),
            null(),
            if secure { WINHTTP_FLAG_SECURE } else { 0 },
        ))?;
        Some((request, connection, session))
    }
}

fn open() -> Option<(Handle, Handle, *mut c_void)> {
    let (request, connection, session) = request(&format!("{SERVER}/api/ws"))?;
    unsafe {
        let ok = WinHttpSetOption(request.0, WINHTTP_OPTION_UPGRADE_TO_WEB_SOCKET, null(), 0) != 0
            && WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) != 0
            && WinHttpReceiveResponse(request.0, null_mut()) != 0;
        if !ok {
            return None;
        }
        let socket = WinHttpWebSocketCompleteUpgrade(request.0, 0);
        (!socket.is_null()).then_some((session, connection, socket))
    }
}

/// 下载一个网址的全部内容，会跟随跳转。不是 200 或者超过 max 就算失败
pub fn get(url: &str, max: usize) -> Option<Vec<u8>> {
    let (request, _connection, _session) = request(url)?;
    let mut body = Vec::new();
    unsafe {
        if WinHttpSendRequest(request.0, null(), 0, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return None;
        }
        let (mut status, mut size) = (0u32, size_of::<u32>() as u32);
        let query = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        let status_at = (&raw mut status).cast();
        if WinHttpQueryHeaders(request.0, query, null(), status_at, &mut size, null_mut()) == 0 || status != 200 {
            return None;
        }
        let mut buffer = [0u8; 16 * 1024];
        loop {
            let mut read = 0u32;
            if WinHttpReadData(request.0, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut read) == 0 {
                return None;
            }
            if read == 0 {
                return Some(body);
            }
            body.extend_from_slice(&buffer[..read as usize]);
            if body.len() > max {
                return None;
            }
        }
    }
}

/// 网线拔掉、电脑睡眠后，连接可能看起来还在。定时发 ping，太久没有回音就断开重连
fn heartbeat(notify: fn()) {
    loop {
        thread::sleep(PING);
        let mut socket = lock(&SOCKET);
        let (Some(handle), Some(heard)) = (socket.handle, socket.heard) else { continue };
        let failed = heard.elapsed() > SILENT || unsafe {
            WinHttpWebSocketSend(
                handle as *mut c_void,
                WINHTTP_WEB_SOCKET_UTF8_MESSAGE_BUFFER_TYPE,
                b"ping".as_ptr().cast(),
                4,
            )
        } != 0;
        if failed {
            // 关闭后，卡在接收里的线程不一定马上返回，所以直接换一个新线程去重连
            socket.close();
            socket.generation += 1;
            let generation = socket.generation;
            drop(socket);
            set_offline(notify);
            spawn(move || loop_connect(generation, notify));
        }
    }
}
