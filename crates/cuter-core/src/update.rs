//! 自动更新检查：读一份 JSON 版本清单，跟当前版本比大小。
//!
//! 为什么自己写 HTTP：项目硬约束是**不新增依赖**（没有 `reqwest` / `ureq`），
//! 而更新检查必须能走 `https`（清单通常挂在 GitHub Releases 之类的站点上）。
//! Windows 自带 WinHTTP（TLS 由 schannel 负责），所以这里分两条腿：
//!
//! | 地址 | 实现 | 依赖 |
//! |------|------|------|
//! | `https://…` | WinHTTP（`winhttp.dll`） | 系统 DLL，零新依赖 |
//! | `http://…` | 自己拼请求 + `TcpStream`（复用 `ocr::http_ocr::split_response`） | 零新依赖 |
//!
//! 清单格式（自己定，谁部署谁填地址，本项目没有官方发布渠道）：
//!
//! ```json
//! { "version": "0.1.47", "url": "https://example.com/cuter-0.1.47-x64-setup.exe",
//!   "notes": "修了几个问题" }
//! ```
//!
//! `url` 与 `notes` 可以缺省：只想知道"有没有新版本"的部署可以只写 `version`。

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use crate::ocr::http_ocr::split_response_bytes;
use crate::ocr::json::{self, Json};

/// 默认超时：更新检查是后台小动作，别把线程挂太久。
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(15);

/// 清单最大字节数（防止对面给个巨大的响应把内存吃光）。
pub const MAX_BODY: usize = 1024 * 1024;

/// 第一次失败后等多久再试：开机那几秒网络栈经常还没就绪，等一下比立刻放弃有用。
const RETRY_BACKOFF: Duration = Duration::from_millis(600);
/// 一次取回清单最多尝试的次数（首次 + 一次重试）。
const FETCH_ATTEMPTS: u32 = 2;
/// HTTP 默认端口。
const DEFAULT_HTTP_PORT: u16 = 80;
/// HTTPS 默认端口。
const DEFAULT_HTTPS_PORT: u16 = 443;
/// HTTP 成功状态码。
const HTTP_OK: u16 = 200;
/// 读响应时每次从套接字读取的缓冲区字节数。
const READ_BUFFER_BYTES: usize = 8192;

/// 一份版本清单。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UpdateManifest {
    /// 发布方声明的版本号（可以带前导 `v`）。
    pub version: String,
    /// 下载页 / 安装包地址，可能为空。
    pub url: String,
    /// 这版改了什么，可能为空。
    pub notes: String,
}

impl UpdateManifest {
    /// 解析清单。`version` 必须有，其余可缺。
    pub fn parse(text: &str) -> Result<Self, String> {
        // 包一层：直接把 JSON 解析器的"第 N 字节处…"扔给用户，看不出是清单写错了
        let value = json::parse(text).map_err(|err| format!("清单不是合法 JSON：{err}"))?;
        let version = value
            .get("version")
            .and_then(Json::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .ok_or_else(|| "清单里没有 version 字段".to_owned())?;
        let raw_url = value.get("url").and_then(Json::as_str).unwrap_or_default();
        if raw_url.chars().any(char::is_control) {
            return Err("清单的 url 字段包含控制字符".to_owned());
        }
        let url = raw_url.trim();
        if !url.is_empty() {
            // 下载页最终交给 explorer 打开；只接受真正的 http/https 地址，
            // 不能是本地路径、UNC、file:/javascript: 等会被 shell 解释的目标。
            split_url(url).map_err(|err| format!("清单的 url 字段不合法：{err}"))?;
        }
        let notes = value
            .get("notes")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned();
        Ok(Self {
            version: version.to_owned(),
            url: url.to_owned(),
            notes,
        })
    }

    /// 这份清单是不是比 `current` 新。
    #[must_use]
    pub fn is_newer_than(&self, current: &str) -> bool {
        is_newer(current, &self.version)
    }
}

/// `candidate` 是否比 `current` 新。
///
/// 前导 `v` 忽略；数字主干缺少的段当 0（`0.2` 比 `0.1.46` 新，
/// `0.1.46` 与 `0.1.46.0` 相同）。按 SemVer 的含义处理后缀：`-` 后的预发布版本
/// 低于同主干的正式版本，`+` 后的构建元数据不参与比较；预发布标识按数字/字典序比较。
#[must_use]
pub fn is_newer(current: &str, candidate: &str) -> bool {
    let (left, left_pre) = version_parts(current);
    let (right, right_pre) = version_parts(candidate);
    for index in 0..left.len().max(right.len()) {
        let a = left.get(index).copied().unwrap_or(0);
        let b = right.get(index).copied().unwrap_or(0);
        if a != b {
            return b > a;
        }
    }
    match (left_pre, right_pre) {
        (None, None) => false,
        // 正式版比同主干的预发布新，旧预发布不会反向“更新”正式版。
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (Some(old), Some(new)) => compare_prerelease(old, new).is_lt(),
    }
}

fn version_parts(version: &str) -> (Vec<u64>, Option<&str>) {
    let version = version.trim().trim_start_matches(['v', 'V']);
    // Build metadata 永远不改变优先级。
    let version = version.split_once('+').map_or(version, |(head, _)| head);
    let (core, prerelease) = match version.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (version, None),
    };
    let core = core
        .split('.')
        .map(|part| part.parse::<u64>().unwrap_or(0))
        .collect();
    (core, prerelease)
}

fn compare_prerelease(left: &str, right: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    for (a, b) in left.split('.').zip(right.split('.')) {
        let a_numeric = !a.is_empty() && a.bytes().all(|b| b.is_ascii_digit());
        let b_numeric = !b.is_empty() && b.bytes().all(|b| b.is_ascii_digit());
        let ordering = match (a_numeric, b_numeric) {
            (true, true) => {
                // 不把标识符转成 u64，避免超长数字溢出后误判相等。
                let a = a.trim_start_matches('0');
                let b = b.trim_start_matches('0');
                (a.len(), a).cmp(&(b.len(), b))
            }
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => a.cmp(b),
        };
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
    left.split('.').count().cmp(&right.split('.').count())
}

/// 请求体准备好了以后要连哪里。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    tls: bool,
    /// 不含 IPv6 方括号的主机名或 IP 字面量（可直接交给 `ToSocketAddrs`）。
    host: String,
    port: u16,
    path: String,
}

impl Target {
    fn is_ipv6_literal(&self) -> bool {
        self.host.parse::<std::net::Ipv6Addr>().is_ok()
    }

    /// IPv6 字面量在 URL、HTTP Host 与 WinHTTP 中都必须带方括号。
    fn bracketed_host(&self) -> String {
        if self.is_ipv6_literal() {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        }
    }

    /// HTTP/1.1 `Host`：IPv6 加方括号；非默认端口也不能省略（RFC 9110 §7.2）。
    fn host_header(&self) -> String {
        let host = self.bracketed_host();
        let default_port = if self.tls {
            DEFAULT_HTTPS_PORT
        } else {
            DEFAULT_HTTP_PORT
        };
        if self.port == default_port {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }
}

fn split_url(url: &str) -> Result<Target, String> {
    // 控制字符会截断/注入 HTTP 请求行（或随 explorer 传给 shell），必须先于 trim 拒绝。
    if url.chars().any(char::is_control) {
        return Err("地址里不能包含控制字符".to_owned());
    }
    let url = url.trim();
    if url.chars().any(char::is_whitespace) {
        return Err("地址里不能包含空白字符".to_owned());
    }
    let (rest, tls, default_port) = if let Some(rest) = url.strip_prefix("https://") {
        (rest, true, DEFAULT_HTTPS_PORT)
    } else if let Some(rest) = url.strip_prefix("http://") {
        (rest, false, DEFAULT_HTTP_PORT)
    } else {
        return Err("地址必须以 http:// 或 https:// 开头".to_owned());
    };
    let (authority, path) = match rest.find(['/', '?', '#']) {
        Some(index) if rest.as_bytes()[index] == b'/' => (&rest[..index], rest[index..].to_owned()),
        Some(index) => (&rest[..index], format!("/{}", &rest[index..])),
        None => (rest, "/".to_owned()),
    };
    let (host, port) = parse_authority(authority, default_port)?;
    // GET 目标不能带片段（fragment 只属于浏览器端）。
    let path = path
        .split('#')
        .next()
        .filter(|path| !path.is_empty())
        .unwrap_or("/")
        .to_owned();
    Ok(Target {
        tls,
        host,
        port,
        path,
    })
}

/// 拆 `authority`（主机[:端口]），支持方括号包围的 IPv6 字面量。
fn parse_authority(authority: &str, default_port: u16) -> Result<(String, u16), String> {
    if authority.is_empty() {
        return Err("地址里没有主机名".to_owned());
    }
    if authority.contains('@') {
        return Err("地址不支持用户信息（user@host）".to_owned());
    }
    let (host, port) = if let Some(bracketed) = authority.strip_prefix('[') {
        parse_bracketed_authority(bracketed, default_port)?
    } else {
        parse_plain_authority(authority, default_port)?
    };
    if host.is_empty() || host.chars().any(char::is_whitespace) {
        return Err("地址里没有主机名".to_owned());
    }
    if port == 0 {
        return Err("端口必须在 1..=65535 之间".to_owned());
    }
    Ok((host, port))
}

/// 拆方括号 IPv6 字面量（`bracketed` 是 `[` 之后的部分）。
fn parse_bracketed_authority(bracketed: &str, default_port: u16) -> Result<(String, u16), String> {
    // IPv6 字面量：`[::1]`、`[::1]:8866`、`[2001:db8::1]/path`。
    let Some(close) = bracketed.find(']') else {
        return Err("IPv6 地址缺少右方括号 ]".to_owned());
    };
    let host = &bracketed[..close];
    if host.is_empty() {
        return Err("地址里没有主机名".to_owned());
    }
    if host.parse::<std::net::Ipv6Addr>().is_err() {
        return Err(format!("方括号里的不是合法 IPv6 地址：{host}"));
    }
    let after = &bracketed[close + 1..];
    let port = if after.is_empty() {
        default_port
    } else if let Some(port) = after.strip_prefix(':') {
        if port.is_empty() {
            return Err("端口不能为空".to_owned());
        }
        port.parse::<u16>()
            .map_err(|_| format!("端口不是数字：{port}"))?
    } else {
        return Err("IPv6 字面量的右方括号后只能跟 :端口".to_owned());
    };
    Ok((host.to_owned(), port))
}

/// 拆不含方括号的 `主机[:端口]`。
fn parse_plain_authority(authority: &str, default_port: u16) -> Result<(String, u16), String> {
    if authority.contains('[') || authority.contains(']') {
        return Err("IPv6 字面量必须完整地写在方括号里".to_owned());
    }
    if authority.matches(':').count() > 1 {
        return Err("IPv6 地址必须用方括号包围，例如 [::1]:8866".to_owned());
    }
    match authority.rsplit_once(':') {
        Some((_, "")) => Err("端口不能为空".to_owned()),
        Some((host, port)) => {
            let port: u16 = port.parse().map_err(|_| format!("端口不是数字：{port}"))?;
            Ok((host.to_owned(), port))
        }
        None => Ok((authority.to_owned(), default_port)),
    }
}

/// 取回清单原文。
///
/// 失败重试一次：更新检查多在开机后跑，那一刻网络栈经常还没就绪
/// （Wi-Fi 刚关联、代理刚起来），一次失败不代表地址写错了。解析失败不重试
/// ——同样的一份 JSON 再取十次也还是那份错的。
pub fn fetch(url: &str, timeout: Duration) -> Result<String, String> {
    let target = split_url(url)?;
    let started = Instant::now();
    let mut last = String::new();
    for attempt in 0..FETCH_ATTEMPTS {
        if attempt > 0 {
            // 重试退避也计入总预算；不够退避+一次实际尝试就不重试。
            if remaining(started, timeout).is_none_or(|left| left <= RETRY_BACKOFF) {
                break;
            }
            std::thread::sleep(RETRY_BACKOFF);
        }
        let Some(left) = remaining(started, timeout) else {
            if last.is_empty() {
                last = format!("更新检查超过 {} ms 总时限", timeout.as_millis());
            }
            break;
        };
        let outcome = if target.tls {
            fetch_tls(&target, left)
        } else {
            fetch_plain(&target, left)
        };
        match outcome {
            Ok(text) => return Ok(text),
            Err(err) => last = err,
        }
    }
    Err(last)
}

fn remaining(started: Instant, budget: Duration) -> Option<Duration> {
    let left = budget.saturating_sub(started.elapsed());
    (!left.is_zero()).then_some(left)
}

// ---------------------------------------------------------------------------
// http://：自己拼一句话的 GET
// ---------------------------------------------------------------------------

fn fetch_plain(target: &Target, timeout: Duration) -> Result<String, String> {
    let started = Instant::now();
    let mut stream = connect_plain(target, started, timeout)?;
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: {}\r\nAccept: application/json\r\nConnection: close\r\n\r\n",
        target.path,
        target.host_header(),
        user_agent()
    );
    write_all_before(&mut stream, request.as_bytes(), started, timeout)
        .map_err(|err| io_failure("发送请求失败", err, timeout))?;
    let raw = read_limited_before(&mut stream, started, timeout)
        .map_err(|err| io_failure("读取响应失败", err, timeout))?;
    if raw.len() > MAX_BODY {
        return Err(format!("更新清单响应超过 {MAX_BODY} 字节上限，放弃"));
    }
    let (status, body) = split_response_bytes(&raw).map_err(|err| err.to_string())?;
    if status != HTTP_OK {
        return Err(format!("服务器返回 HTTP {status}"));
    }
    Ok(body)
}

/// 逐个解析地址分时间片连接 `target`；第一个地址超时不能吞掉所有总预算。
fn connect_plain(
    target: &Target,
    started: Instant,
    timeout: Duration,
) -> Result<TcpStream, String> {
    let addresses: Vec<std::net::SocketAddr> = (target.host.as_str(), target.port)
        .to_socket_addrs()
        .map_err(|err| format!("解析主机名失败：{err}"))?
        .collect();
    if addresses.is_empty() {
        return Err(format!("解析主机名失败：{}", target.host));
    }
    let mut last = "没有可用地址".to_owned();
    let mut stream = None;
    for (index, address) in addresses.iter().enumerate() {
        let Some(left) = remaining(started, timeout) else {
            last = format!("超过 {} ms 总时限", timeout.as_millis());
            break;
        };
        // 给每个解析地址保留时间片：第一个地址超时不能吞掉所有总预算，
        // 否则 `localhost` 的 ::1 不通时永远不会尝试 127.0.0.1。
        let attempts_left = u32::try_from(addresses.len() - index).unwrap_or(1).max(1);
        let attempt = (left / attempts_left)
            .max(Duration::from_millis(1))
            .min(left);
        match TcpStream::connect_timeout(address, attempt) {
            Ok(connected) => {
                stream = Some(connected);
                break;
            }
            Err(err) => last = format!("{address}：{err}"),
        }
    }
    stream.ok_or_else(|| format!("连接 {}:{} 失败：{last}", target.host, target.port))
}

fn io_failure(prefix: &str, err: std::io::Error, timeout: Duration) -> String {
    if matches!(
        err.kind(),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock
    ) {
        format!("{prefix}：超过 {} ms 总时限", timeout.as_millis())
    } else {
        format!("{prefix}：{err}")
    }
}

fn write_all_before(
    stream: &mut TcpStream,
    mut data: &[u8],
    started: Instant,
    budget: Duration,
) -> std::io::Result<()> {
    while !data.is_empty() {
        let left = remaining(started, budget)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::TimedOut, "超过总时限"))?;
        stream.set_write_timeout(Some(left))?;
        match stream.write(data) {
            Ok(0) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WriteZero,
                    "连接已关闭，未能写入数据",
                ));
            }
            Ok(written) => data = &data[written..],
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => {}
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

/// 最多读 `MAX_BODY + 1` 字节：多出的 1 字节专门用于识别并报告超限。
fn read_limited_before(
    stream: &mut TcpStream,
    started: Instant,
    budget: Duration,
) -> std::io::Result<Vec<u8>> {
    let cap = MAX_BODY + 1;
    let mut raw = Vec::new();
    let mut buf = [0u8; READ_BUFFER_BYTES];
    while raw.len() < cap {
        let left = remaining(started, budget)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::TimedOut, "超过总时限"))?;
        stream.set_read_timeout(Some(left))?;
        let room = (cap - raw.len()).min(buf.len());
        match stream.read(&mut buf[..room]) {
            Ok(0) => break,
            Ok(read) => raw.extend_from_slice(&buf[..read]),
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
    Ok(raw)
}

fn user_agent() -> String {
    format!("Cuter/{}", crate::VERSION)
}

// ---------------------------------------------------------------------------
// https://：WinHTTP（系统 TLS，零新依赖）
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod winhttp {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::time::{Duration, Instant};

    use super::HTTP_OK;

    type Handle = *mut c_void;

    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;

    #[link(name = "winhttp")]
    unsafe extern "system" {
        // Rule-Exception: RUST-FUNC 外部 WinHTTP 原生签名固定为 5 个参数，不能改形状。
        fn WinHttpOpen(
            agent: *const u16,
            access_type: u32,
            proxy: *const u16,
            bypass: *const u16,
            flags: u32,
        ) -> Handle;
        fn WinHttpConnect(session: Handle, server: *const u16, port: u16, reserved: u32) -> Handle;
        // Rule-Exception: RUST-FUNC 外部 WinHTTP 原生签名固定为 7 个参数，不能改形状。
        fn WinHttpOpenRequest(
            connect: Handle,
            verb: *const u16,
            object: *const u16,
            version: *const u16,
            referrer: *const u16,
            accept_types: *const *const u16,
            flags: u32,
        ) -> Handle;
        // Rule-Exception: RUST-FUNC 外部 WinHTTP 原生签名固定为 5 个参数，不能改形状。
        fn WinHttpSetTimeouts(
            handle: Handle,
            resolve: i32,
            connect: i32,
            send: i32,
            receive: i32,
        ) -> i32;
        // Rule-Exception: RUST-FUNC 外部 WinHTTP 原生签名固定为 7 个参数，不能改形状。
        fn WinHttpSendRequest(
            request: Handle,
            headers: *const u16,
            headers_len: u32,
            optional: *const c_void,
            optional_len: u32,
            total_len: u32,
            context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(request: Handle, reserved: *mut c_void) -> i32;
        // Rule-Exception: RUST-FUNC 外部 WinHTTP 原生签名固定为 6 个参数，不能改形状。
        fn WinHttpQueryHeaders(
            request: Handle,
            info_level: u32,
            name: *const u16,
            buffer: *mut c_void,
            buffer_len: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpQueryDataAvailable(request: Handle, available: *mut u32) -> i32;
        fn WinHttpReadData(
            request: Handle,
            buffer: *mut c_void,
            to_read: u32,
            read: *mut u32,
        ) -> i32;
        fn WinHttpCloseHandle(handle: Handle) -> i32;
    }

    fn wide(text: &str) -> Vec<u16> {
        std::ffi::OsStr::new(text)
            .encode_wide()
            .chain([0])
            .collect()
    }

    /// 句柄的 RAII 壳：无论从哪条路径退出都会关掉，FFI 里最容易漏的就是这个。
    struct Handle_(Handle);

    impl Drop for Handle_ {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `Handle_` 独占这个非空的 WinHTTP 句柄，并且只在 Drop 中关闭一次，
                // 关闭后不会再被使用；`WinHttpCloseHandle` 接受会话、连接和请求三种句柄。
                unsafe { WinHttpCloseHandle(self.0) };
            }
        }
    }

    fn last_error(what: &str) -> String {
        format!("{what} 失败：{}", std::io::Error::last_os_error())
    }

    /// 本次请求的总时限：开始时刻与预算。
    #[derive(Clone, Copy)]
    struct Deadline {
        started: Instant,
        timeout: Duration,
    }

    impl Deadline {
        fn new(timeout: Duration) -> Self {
            Self {
                started: Instant::now(),
                timeout,
            }
        }

        /// 把剩余预算（毫秒，至少 1）应用到 WinHTTP 句柄；预算耗尽则报错。
        fn apply_to(self, handle: Handle) -> Result<(), String> {
            let left = self.timeout.saturating_sub(self.started.elapsed());
            if left.is_zero() {
                return Err(format!(
                    "更新检查超过 {} ms 总时限",
                    self.timeout.as_millis()
                ));
            }
            let millis = i32::try_from(left.as_millis().max(1)).unwrap_or(i32::MAX);
            // SAFETY: `handle` 是调用方持有的有效 WinHTTP 句柄；配置多个 i32 毫秒超时
            // 不会解引用任何指针。
            if unsafe { WinHttpSetTimeouts(handle, millis, millis, millis, millis) } == 0 {
                return Err(last_error("WinHttpSetTimeouts"));
            }
            Ok(())
        }
    }

    /// WinHTTP GET 的输入参数。
    pub struct GetRequest<'a> {
        /// 主机（IPv6 字面量需带方括号）。
        pub host: &'a str,
        /// 端口。
        pub port: u16,
        /// 请求路径（含查询）。
        pub path: &'a str,
        /// 总时限。
        pub timeout: Duration,
        /// 响应体字节上限。
        pub max_body: usize,
    }

    /// 打开 WinHTTP 会话并应用总时限。
    fn open_session(deadline: Deadline) -> Result<Handle_, String> {
        let agent = wide(&format!("Cuter/{}", crate::VERSION));
        // SAFETY: `agent` 是以 NUL 结尾的 UTF-16，且在调用期间存活；代理与旁路指针
        // 传空是 WinHTTP 允许的写法，`access_type` 为自动代理模式。
        let session = Handle_(unsafe {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                std::ptr::null(),
                std::ptr::null(),
                0,
            )
        });
        if session.0.is_null() {
            return Err(last_error("WinHttpOpen"));
        }
        deadline.apply_to(session.0)?;
        Ok(session)
    }

    /// 连接主机并应用总时限。
    fn open_connection(
        session: Handle,
        host: &str,
        port: u16,
        deadline: Deadline,
    ) -> Result<Handle_, String> {
        let host_w = wide(host);
        // SAFETY: `session` 是 `Handle_` 持有的有效会话句柄；`host_w` 以 NUL 结尾且
        // 在调用期间存活。函数只复制主机名，不接管任何指针。
        let connect = Handle_(unsafe { WinHttpConnect(session, host_w.as_ptr(), port, 0) });
        if connect.0.is_null() {
            return Err(last_error("WinHttpConnect"));
        }
        deadline.apply_to(connect.0)?;
        Ok(connect)
    }

    /// 创建 GET 请求并应用总时限。
    fn open_request(connect: Handle, path: &str, deadline: Deadline) -> Result<Handle_, String> {
        let verb = wide("GET");
        let object = wide(path);
        // SAFETY: `connect` 有效；`verb` / `object` 都是以 NUL 结尾的 UTF-16 且在调用期间
        // 存活；版本、引用来源和接受类型传空，表示使用 WinHTTP 默认值。
        let request = Handle_(unsafe {
            WinHttpOpenRequest(
                connect,
                verb.as_ptr(),
                object.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                WINHTTP_FLAG_SECURE,
            )
        });
        if request.0.is_null() {
            return Err(last_error("WinHttpOpenRequest"));
        }
        deadline.apply_to(request.0)?;
        Ok(request)
    }

    /// 查询状态码，要求 HTTP 200。
    fn expect_http_ok(request: Handle) -> Result<(), String> {
        let mut status: u32 = 0;
        let mut status_len = u32::try_from(std::mem::size_of::<u32>()).unwrap_or(4);
        // SAFETY: `request` 有效；状态码写入栈上的 `status`，`status_len` 说明它正好是
        // 4 字节（`u32`），与查询级别 `WINHTTP_QUERY_FLAG_NUMBER` 要求的布局一致。
        let ok = unsafe {
            WinHttpQueryHeaders(
                request,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                std::ptr::addr_of_mut!(status).cast(),
                &mut status_len,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(last_error("WinHttpQueryHeaders"));
        }
        if status != u32::from(HTTP_OK) {
            return Err(format!("服务器返回 HTTP {status}"));
        }
        Ok(())
    }

    /// 读完响应体（最多 `max_body` 字节）；空 available 表示结束。
    fn read_body(request: Handle, deadline: Deadline, max_body: usize) -> Result<String, String> {
        let mut body: Vec<u8> = Vec::new();
        loop {
            deadline.apply_to(request)?;
            let mut available: u32 = 0;
            // SAFETY: `request` 有效；`available` 指向栈上可写的 u32，由 API 写入可读字节数。
            if unsafe { WinHttpQueryDataAvailable(request, &mut available) } == 0 {
                return Err(last_error("WinHttpQueryDataAvailable"));
            }
            if available == 0 {
                break;
            }
            deadline.apply_to(request)?;
            // 不按服务端声明的 available 直接分配：每次最多读到上限+1 字节，
            // 否则一个声称有数 GB 数据的响应会在检查上限之前先耗尽内存。
            let room = max_body.saturating_add(1).saturating_sub(body.len());
            let want = (available as usize).min(room);
            let mut chunk = vec![0u8; want];
            let mut read: u32 = 0;
            // SAFETY: `request` 有效；`chunk` 已分配 `want` 字节且 `want <= available`，
            // 读取上限 `want as u32` 与缓冲区一致；`read` 指向栈上的 u32。
            // `available` 来自 WinHTTP，是 u32，因此 `want` 不会超过 u32::MAX。
            if unsafe {
                WinHttpReadData(request, chunk.as_mut_ptr().cast(), want as u32, &mut read)
            } == 0
            {
                return Err(last_error("WinHttpReadData"));
            }
            if read == 0 {
                return Err("WinHttpReadData 提前返回 0 字节，响应不完整".to_owned());
            }
            chunk.truncate(read as usize);
            body.extend_from_slice(&chunk);
            if body.len() > max_body {
                return Err(format!("更新清单响应超过 {max_body} 字节上限，放弃"));
            }
        }
        Ok(String::from_utf8_lossy(&body).into_owned())
    }

    pub fn get(request: GetRequest<'_>) -> Result<String, String> {
        let GetRequest {
            host,
            port,
            path,
            timeout,
            max_body,
        } = request;
        let deadline = Deadline::new(timeout);
        let session = open_session(deadline)?;
        let connect = open_connection(session.0, host, port, deadline)?;
        let request = open_request(connect.0, path, deadline)?;
        // SAFETY: `request` 有效；这是无附加请求头、无请求体的 GET，头指针与体指针传空
        // 且长度均为 0，WinHTTP 不会解引用它们。
        if unsafe { WinHttpSendRequest(request.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, 0) }
            == 0
        {
            return Err(last_error("WinHttpSendRequest"));
        }
        // SAFETY: `request` 有效；第二个参数是保留参数，按文档要求传空。
        if unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) } == 0 {
            return Err(last_error("WinHttpReceiveResponse"));
        }
        expect_http_ok(request.0)?;
        read_body(request.0, deadline, max_body)
    }
}

#[cfg(windows)]
fn fetch_tls(target: &Target, timeout: Duration) -> Result<String, String> {
    // WinHttpConnect 对 IPv6 要求带方括号的字面量（与 URL/Host 的写法一致）。
    let host = target.bracketed_host();
    winhttp::get(winhttp::GetRequest {
        host: &host,
        port: target.port,
        path: &target.path,
        timeout,
        max_body: MAX_BODY,
    })
}

#[cfg(not(windows))]
fn fetch_tls(_target: &Target, _timeout: Duration) -> Result<String, String> {
    Err("自动更新检查的 https 目前只用 Windows 的 WinHTTP 实现".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;

    #[test]
    fn newer_versions_win() {
        assert!(is_newer("0.1.46", "0.1.47"));
        assert!(is_newer("0.1.46", "v0.2"));
        assert!(is_newer("0.1.46", "0.1.46.1"));
        assert!(!is_newer("0.1.46", "0.1.46"));
        assert!(!is_newer("0.1.46", "0.1.45"));
        assert!(
            !is_newer("0.1.46", "0.1.46-rc1"),
            "同一版本的预发布不算更新"
        );
        assert!(is_newer("1.0", "1.0.1"));
        // SemVer 后缀：旧预发布不能把正式版“升级”回去；正式版高于自己的 RC；
        // 构建元数据不同不构成新版本；预发布标识按数字/字典序比较。
        assert!(!is_newer("0.2.0", "0.2.0-rc.1"));
        assert!(is_newer("0.2.0-rc.1", "0.2.0"));
        assert!(!is_newer("1.0.0+build.1", "1.0.0+build.2"));
        assert!(is_newer("1.0.0-alpha.1", "1.0.0-alpha.2"));
        assert!(is_newer("1.0.0-alpha.2", "1.0.0-beta.1"));
        assert!(!is_newer("1.0.0-rc.1", "1.0.0-rc.1+build.7"));
        assert!(is_newer("1.0.0-alpha.9", "1.0.0-alpha.10"));
        assert!(is_newer("1.0.0-1", "1.0.0-alpha"));
        assert!(is_newer("1.0.0-alpha.1", "1.0.0-alpha.1.1"));
    }

    #[test]
    fn the_manifest_needs_a_version() {
        let manifest = UpdateManifest::parse(
            r#"{"version":" v0.2 ", "url":"https://example.com/a.exe", "notes":"修了几个问题"}"#,
        )
        .expect("清单该能解析");
        assert_eq!(manifest.version, "v0.2");
        assert_eq!(manifest.url, "https://example.com/a.exe");
        assert_eq!(manifest.notes, "修了几个问题");
        assert!(manifest.is_newer_than("0.1.46"));

        // 只写 version 也认
        let bare = UpdateManifest::parse(r#"{"version":"0.1.47"}"#).expect("只写版本号也该认");
        assert_eq!(bare.url, "");
        assert_eq!(bare.notes, "");

        assert!(UpdateManifest::parse(r#"{"url":"https://example.com"}"#).is_err());
        assert!(UpdateManifest::parse("不是 JSON").is_err());
    }

    #[test]
    fn manifest_download_url_only_accepts_safe_http_or_https() {
        // 自托管更新允许明文 http；不能因为安全校验把局域网服务一刀切禁掉。
        let local = UpdateManifest::parse(
            r#"{"version":"1.2.3","url":"http://192.168.1.8:8866/cuter-setup.exe?arch=x64"}"#,
        )
        .expect("局域网 http 更新地址必须可用");
        assert_eq!(
            local.url,
            "http://192.168.1.8:8866/cuter-setup.exe?arch=x64"
        );

        let ipv6 = UpdateManifest::parse(
            r#"{"version":"1.2.4","url":"http://[2001:db8::1]:8866/cuter-setup.exe"}"#,
        )
        .expect("IPv6 字面量下载地址应合法");
        assert_eq!(ipv6.url, "http://[2001:db8::1]:8866/cuter-setup.exe");

        for hostile in [
            r#"{"version":"1","url":"C:\\Windows\\System32\\calc.exe"}"#,
            r#"{"version":"1","url":"\\\\server\\share\\setup.exe"}"#,
            r#"{"version":"1","url":"/tmp/setup.exe"}"#,
            r#"{"version":"1","url":"file:///C:/Windows/calc.exe"}"#,
            r#"{"version":"1","url":"javascript:alert(1)"}"#,
            r#"{"version":"1","url":"http:///no-host"}"#,
            r#"{"version":"1","url":"http://:80/no-host"}"#,
            r#"{"version":"1","url":"https://example.com/a\r\nX-Evil: 1"}"#,
            r#"{"version":"1","url":"https://example.com/a b.exe"}"#,
        ] {
            assert!(
                UpdateManifest::parse(hostile).is_err(),
                "危险的下载地址必须被拒绝：{hostile}"
            );
        }
    }

    #[test]
    fn urls_split_into_host_port_and_path() {
        let target = split_url("https://example.com/a/b.json?x=1").expect("https 该能拆");
        assert!(target.tls);
        assert_eq!(target.host, "example.com");
        assert_eq!(target.port, 443);
        assert_eq!(target.path, "/a/b.json?x=1");

        let target = split_url("http://127.0.0.1:8899/update.json").expect("http 该能拆");
        assert!(!target.tls);
        assert_eq!(target.port, 8899);
        assert_eq!(target.path, "/update.json");

        let target = split_url("https://example.com").expect("没有路径也该能拆");
        assert_eq!(target.path, "/");

        let target = split_url("http://example.com?download=1#top").expect("query 无斜杠");
        assert_eq!(target.host, "example.com");
        assert_eq!(target.path, "/?download=1");
        let target = split_url("https://example.com/a#fragment").expect("fragment");
        assert_eq!(target.path, "/a");

        // IPv6 字面量：Target.host 不带括号（供解析/连接），Host/WinHTTP 用带括号形式。
        let target = split_url("http://[::1]:8866/update.json").expect("IPv6 + 端口");
        assert!(!target.tls);
        assert_eq!(target.host, "::1");
        assert_eq!(target.port, 8866);
        assert_eq!(target.path, "/update.json");
        assert_eq!(target.bracketed_host(), "[::1]");
        assert_eq!(target.host_header(), "[::1]:8866");
        assert_eq!(
            target
                .host
                .parse::<std::net::Ipv6Addr>()
                .expect("裸 IPv6 字面量"),
            std::net::Ipv6Addr::LOCALHOST,
            "Target.host 交给系统解析/连接时不带方括号"
        );

        let target =
            split_url("https://[2001:db8::1]/update.json?x=1").expect("IPv6 无端口默认443");
        assert!(target.tls);
        assert_eq!(target.host, "2001:db8::1");
        assert_eq!(target.port, 443);
        assert_eq!(target.path, "/update.json?x=1");
        assert_eq!(target.bracketed_host(), "[2001:db8::1]");
        assert_eq!(target.host_header(), "[2001:db8::1]", "默认端口不写进 Host");

        let target = split_url("http://[2001:db8::1]:80/").expect("IPv6 显式默认端口");
        assert_eq!(target.port, 80);
        assert_eq!(target.host_header(), "[2001:db8::1]");
        let target = split_url("https://[2001:db8::1]:8443/").expect("IPv6 非默认端口");
        assert_eq!(target.port, 8443);
        assert_eq!(target.host_header(), "[2001:db8::1]:8443");

        // Host 头规则：普通域名默认端口不带端口，非默认端口必须带。
        let target = split_url("https://example.com/update.json").expect("https 默认端口");
        assert_eq!(target.host_header(), "example.com");
        let target = split_url("http://example.com:8080/update.json").expect("http 非默认端口");
        assert_eq!(target.host_header(), "example.com:8080");
        let target = split_url("https://example.com:443/update.json").expect("https 显式默认端口");
        assert_eq!(target.host_header(), "example.com");

        assert!(split_url("ftp://example.com/x").is_err());
        assert!(split_url("file:///C:/x").is_err());
        assert!(split_url("javascript:alert(1)").is_err());
        assert!(split_url("https://example.com:abc/x").is_err());
        assert!(split_url("https://example.com:/x").is_err());
        assert!(split_url("https://example.com:0/x").is_err());
        assert!(split_url("https:///x").is_err());
        assert!(split_url("https://:443/x").is_err());
        assert!(split_url("https://user@example.com/x").is_err());
        assert!(split_url("https://example.com/a\r\nX-Evil: 1").is_err());
        assert!(split_url("https://example.com/a b").is_err());

        // IPv6 的畸形/危险写法必须继续拒绝，不能把冒号误当端口分隔符或放行裸字面量。
        for rejected in [
            "http://::1/update.json",
            "http://2001:db8::1/update.json",
            "http://[::1/update.json",
            "http://::1]:8866/update.json",
            "http://[]/update.json",
            "http://[not-ipv6]/update.json",
            "http://[::1]extra/update.json",
            "http://[::1]:/update.json",
            "http://[::1]:abc/update.json",
            "http://[::1]:0/update.json",
            "http://[::1]:65536/update.json",
            "http://user@[::1]/update.json",
            "http://[::1]:8866/a\r\nX-Evil: 1",
            "file://[::1]/etc/passwd",
            "javascript:alert(1)",
        ] {
            assert!(
                split_url(rejected).is_err(),
                "危险/畸形 IPv6 URL 必须拒绝：{rejected}"
            );
        }
        let mapped = split_url("http://[::ffff:127.0.0.1]:8866/update.json")
            .expect("IPv4-mapped IPv6 是合法字面量");
        assert_eq!(mapped.host, "::ffff:127.0.0.1");
        assert_eq!(mapped.host_header(), "[::ffff:127.0.0.1]:8866");
    }

    /// 本机假服务端：证明 http 那条腿真的把清单取回来了（含分块编码）。
    #[test]
    fn the_plain_leg_reads_a_manifest_from_a_local_server() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("该能监听");
        let port = listener.local_addr().expect("该有端口").port();
        let body = r#"{"version":"9.9.9","url":"https://example.com/setup.exe"}"#.to_owned();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("该有连接");
            let mut reader = std::io::BufReader::new(socket.try_clone().expect("该能克隆"));
            let mut line = String::new();
            let mut request = String::new();
            while reader.read_line(&mut line).unwrap_or(0) > 0 {
                request.push_str(&line);
                if line == "\r\n" || line == "\n" {
                    break;
                }
                line.clear();
            }
            assert!(
                request.starts_with("GET /update.json HTTP/1.1"),
                "请求行：{request}"
            );
            assert!(
                request.contains(&format!("Host: 127.0.0.1:{port}\r\n")),
                "非默认端口必须写进 Host 头：{request}"
            );
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(response.as_bytes());
        });

        let text = fetch(
            &format!("http://127.0.0.1:{port}/update.json"),
            Duration::from_secs(5),
        )
        .expect("该能取回清单");
        server.join().expect("服务端线程该正常结束");
        let manifest = UpdateManifest::parse(&text).expect("该能解析清单");
        assert_eq!(manifest.version, "9.9.9");
        assert!(manifest.is_newer_than(crate::VERSION));
    }

    #[test]
    fn the_plain_leg_decodes_byte_split_utf8_chunks() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("该能监听");
        let port = listener.local_addr().expect("该有端口").port();
        let body = r#"{"version":"9.9.9","notes":"中文更新说明"}"#;
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            let mut request = [0u8; 1024];
            let _ = socket.read(&mut request);
            let mut raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            for byte in body.as_bytes() {
                raw.extend_from_slice(b"1\r\n");
                raw.push(*byte);
                raw.extend_from_slice(b"\r\n");
            }
            raw.extend_from_slice(b"0\r\n\r\n");
            socket.write_all(&raw).expect("write");
        });
        let text = fetch(
            &format!("http://127.0.0.1:{port}/update.json"),
            Duration::from_secs(5),
        )
        .expect("按字节解 chunk 后应还原中文");
        server.join().expect("join");
        let manifest = UpdateManifest::parse(&text).expect("parse");
        assert_eq!(manifest.notes, "中文更新说明");
    }

    #[test]
    fn an_oversized_manifest_is_rejected_explicitly_and_total_deadline_is_enforced() {
        // 超限：必须明说超限，不能截断后当作“不是 JSON”。
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let server = std::thread::spawn(move || {
            // `fetch` 对任意 Err 会自动重试一次（用于开机网络未就绪）；这个一次性
            // 假服务要能接住两次请求，否则第二次只能得到“连接被拒绝”，掩盖真正错误。
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().expect("accept");
                let mut buf = [0u8; 4096];
                let _ = socket.read(&mut buf);
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                    MAX_BODY + 1
                );
                let _ = socket.write_all(header.as_bytes());
                let _ = socket.write_all(&vec![b' '; MAX_BODY + 1]);
            }
        });
        let err = fetch(
            &format!("http://127.0.0.1:{port}/update.json"),
            Duration::from_secs(5),
        )
        .expect_err("超过清单上限必须报错");
        assert!(err.contains("超过") && err.contains("上限"), "{err}");
        server.join().expect("server");

        // 慢滴：多次小读取不能把总预算续成无限；耗完首轮预算后也不再等待重试退避。
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("accept");
            let mut request = [0u8; 1024];
            let _ = socket.read(&mut request);
            if socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n")
                .is_err()
            {
                return;
            }
            for _ in 0..30 {
                if socket.write_all(b" ").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(40));
            }
        });
        let started = Instant::now();
        let err = fetch(
            &format!("http://127.0.0.1:{port}/update.json"),
            Duration::from_millis(150),
        )
        .expect_err("慢滴响应必须超时");
        let elapsed = started.elapsed();
        assert!(err.contains("总时限"), "{err}");
        assert!(
            elapsed < Duration::from_millis(750),
            "总时限失效：{elapsed:?}"
        );
        server.join().expect("server");
    }

    /// 真的走一次 https（需要网络，默认不跑：`cargo test -p cuter-core -- --ignored`）。
    #[test]
    #[ignore = "需要外网"]
    fn the_tls_leg_reaches_a_real_https_site() {
        let text = fetch("https://example.com/", Duration::from_secs(20))
            .expect("https 请求该成功（有网络的话）");
        assert!(
            text.contains("<html") || text.contains("<!doctype"),
            "该拿到 HTML"
        );
    }
}
