//! 日志：控制台 + 落盘（按大小滚动）。
//!
//! ## 为什么必须落盘
//!
//! 这是一个**常驻托盘、平时没有窗口**的程序：用户说"它没反应"时，控制台早就被
//! [`crate::detach_orphan_console`] 丢掉了，我们手里什么都没有。所以日志同时写两份：
//! 一份照旧给 stderr（`tools/probe/*.ps1` 会 grep 它以做断言），
//! 一份写进 `%APPDATA%\Cuter\logs\cuter.log`，用户可以直接发给我们。
//!
//! ## 设计要点
//!
//! * **格式完全一致**：文件那一份只是把 env_logger 的 writer 换掉，
//!   所以控制台与文件里的时间戳、级别、模块路径都一样，对照着看不需要翻译；
//! * **跨进程串行 + 按写入量滚动**：GUI 与并行无界面命令共享同一个 `cuter.log`。
//!   每次写入都用按日志目录命名的 Windows 互斥体串行化；在锁内重新打开当前
//!   `cuter.log`、判断阈值、必要时滚动、完整写入并关闭。任何进程都不在两次写入之间
//!   持有旧文件句柄，因此别的进程滚动后不会再往被改名的 `.1` 里写；
//!   最多保留 [`KEEP_FILES`] 份，长驻进程也不会无限增长；
//! * **任何一步失败都只降级**（退回"只有控制台"），绝不让程序因为写不了日志起不来；
//! * `File` 不做缓冲，每条日志都直接落盘——崩溃时最后一行必须还在。

use cuter_ui::{fill, tr};

use std::fs::{File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use cuter_core::config::Config;

/// 单个日志文件的上限；每次写入前/后都检查是否达到阈值。
const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
/// 保留的文件数：`cuter.log`、`cuter.log.1`、`cuter.log.2`。
const KEEP_FILES: u32 = 3;

/// 实际生效的日志文件路径（写不进去时为 `None`）。
static LOG_FILE: OnceLock<Option<PathBuf>> = OnceLock::new();
/// 是否允许在 panic 时弹窗（只在 GUI 路径下打开；CLI 路径靠 stderr）。
static PANIC_DIALOG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PANIC_OCCURRED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// 日志目录：`%APPDATA%\Cuter\logs`。
#[must_use]
pub fn log_dir() -> PathBuf {
    Config::config_dir().join("logs")
}

/// 主日志文件。
#[must_use]
pub fn log_file_path() -> PathBuf {
    log_dir().join("cuter.log")
}

/// 初始化日志。返回实际生效的日志文件路径（写不进去时为 `None`）。
///
/// 幂等：重复调用直接返回首次初始化得到的路径，不会重新打开/滚动旧 logger
/// 正在使用的日志文件，也不会再次尝试注册全局 logger。
pub fn init() -> Option<PathBuf> {
    // `log::set_boxed_logger` 只允许一次；已初始化时直接返回旧路径，不能再打开/滚动
    // 一个旧 logger 仍在写的文件。
    if LOG_FILE.get().is_some() {
        return LOG_FILE.get().cloned().flatten();
    }

    let filter = std::env::var("CUTER_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .unwrap_or_else(|_| "info".to_owned());

    let console = LoggerBuilder::new(&filter).build();

    let file = open_log_file();
    let path = file.as_ref().map(|(path, _)| path.clone());
    let combined: Box<dyn log::Log> = match file {
        Some((_, file)) => {
            let file_logger = LoggerBuilder::new(&filter).pipe(Box::new(file)).build();
            Box::new(MultiLogger {
                console: Box::new(console),
                file: Some(Box::new(file_logger)),
            })
        }
        None => Box::new(console),
    };

    // 过滤在 logger 的 `enabled()` 里真正生效；这里的 max_level 只是别让宏提前短路。
    if log::set_boxed_logger(combined).is_ok() {
        log::set_max_level(log::LevelFilter::Trace);
    }
    let _ = LOG_FILE.set(path.clone());
    path
}

/// panic 时是否弹一个提示框（GUI 路径下打开；CLI 路径下不要弹）。
pub fn enable_panic_dialog() {
    PANIC_DIALOG.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// 装一个 panic hook：把 panic 写进日志，GUI 模式下再弹一个明确的提示。
///
/// 没有它的话，一个常驻托盘的程序 panic 之后就是"闪一下消失"：用户既不知道发生了什么，
/// 我们也没有任何现场。**这是"出错有据可查"的底线。**
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        PANIC_OCCURRED.store(true, std::sync::atomic::Ordering::Relaxed);
        let where_ = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_else(|| "位置未知".to_owned());
        log::error!("程序内部错误（{where_}）：{info}");
        match log_file() {
            Some(path) => log::error!("详细日志：{}", path.display()),
            None => log::error!("日志没有落盘，上面的内容就是全部现场"),
        }
        log::logger().flush();

        if PANIC_DIALOG.load(std::sync::atomic::Ordering::Relaxed) {
            let tail = match log_file() {
                Some(path) => fill!(tr!("\n\n详细日志已经写到：\n{}"), path.display()),
                None => String::new(),
            };
            show_error_dialog(&fill!(
                tr!("Cuter 遇到了内部错误，需要重启。\n\n{}{}"),
                info,
                tail
            ));
        }
        previous(info);
    }));
}

/// 本进程是否记录过 panic。主线程被 winit 重新抛出的 panic 捕获后，据此自动拉起托盘实例。
#[must_use]
pub fn had_panic() -> bool {
    PANIC_OCCURRED.load(std::sync::atomic::Ordering::Relaxed)
}

/// 日志文件路径（`init` 之后可用）。
#[must_use]
pub fn log_file() -> Option<PathBuf> {
    LOG_FILE.get().cloned().flatten()
}

// ---------------------------------------------------------------------------
// 内部实现
// ---------------------------------------------------------------------------

/// 一层薄封装，免得上面重复写一遍 env_logger 的构建链。
struct LoggerBuilder {
    builder: env_logger::Builder,
}

impl LoggerBuilder {
    fn new(filter: &str) -> Self {
        let mut builder = env_logger::Builder::new();
        builder.parse_filters(filter);
        builder.format_timestamp_millis();
        // 行首带进程号：日志是**追加**写的，同一个文件里可能落进相邻两次启动的内容
        // （便携模式下更是如此）。没有 pid 时，"同一句话出现两遍"分不清是"同一条被写了
        // 两次"还是"两个进程各写了一次"——见 HANDOFF 第 88 节。
        //
        // `CUTER_LOG_SEQ=1` 时再加 `seq=`（每次**格式化**自增）和 `tid=`（线程号）：
        // 排查"同一句写两遍"时，两条的 seq 相差 1 说明是两次格式化（同一记录走两个
        // 输出端，或两条记录），相差 2 说明中间那条（控制台那份）也落进了同一个文件。
        let seq_mode = std::env::var_os("CUTER_LOG_SEQ").is_some();
        builder.format(move |buf, record| {
            use std::io::Write as _;
            static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            if seq_mode {
                let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                writeln!(
                    buf,
                    "[{} {:>5} {} pid={} seq={} tid={:?}] {}",
                    buf.timestamp_millis(),
                    record.level(),
                    record.target(),
                    std::process::id(),
                    seq,
                    std::thread::current().id(),
                    record.args()
                )
            } else {
                writeln!(
                    buf,
                    "[{} {:>5} {} pid={}] {}",
                    buf.timestamp_millis(),
                    record.level(),
                    record.target(),
                    std::process::id(),
                    record.args()
                )
            }
        });
        builder.target(env_logger::Target::Stderr);
        Self { builder }
    }

    fn pipe(mut self, writer: Box<dyn std::io::Write + Send + 'static>) -> Self {
        self.builder.target(env_logger::Target::Pipe(writer));
        self
    }

    fn build(mut self) -> env_logger::Logger {
        self.builder.build()
    }
}

/// 按日志目录命名的跨进程锁名。
///
/// 名字必须对同一目录在各进程间稳定一致；不依赖 `DefaultHasher` 的未承诺算法，
/// 这里用固定的 FNV-1a 对规范化路径的 UTF-16（ASCII 小写化）做 64 位散列。
#[cfg(windows)]
fn log_lock_name(dir: &Path) -> String {
    use std::os::windows::ffi::OsStrExt;

    let normalized = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for unit in normalized.as_os_str().encode_wide() {
        let unit = if (u16::from(b'A')..=u16::from(b'Z')).contains(&unit) {
            unit + 32
        } else {
            unit
        };
        hash ^= u64::from(unit);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("Local\\cuter-log-{hash:016x}")
}

/// 跨进程日志锁。持有期间才可读取/写入/滚动对应的日志目录。
#[cfg(windows)]
struct LogLock {
    handle: windows::Win32::Foundation::HANDLE,
}

#[cfg(windows)]
impl LogLock {
    fn acquire(dir: &Path) -> io::Result<Self> {
        use windows::Win32::Foundation::{CloseHandle, WAIT_ABANDONED, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{CreateMutexW, INFINITE, WaitForSingleObject};
        use windows::core::PCWSTR;

        let name: Vec<u16> = log_lock_name(dir)
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        // SAFETY: name 是以 NUL 结尾的 UTF-16；不要求初始所有权，失败时返回 Err。
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }
            .map_err(io::Error::other)?;
        // SAFETY: handle 是刚创建/打开的有效互斥体；WAIT_ABANDONED 表示上一个持有者
        // 崩溃但句柄已由内核关闭，我们取得了所有权，仍需按正常路径 ReleaseMutex。
        let wait = unsafe { WaitForSingleObject(handle, INFINITE) };
        if wait != WAIT_OBJECT_0 && wait != WAIT_ABANDONED {
            let err = io::Error::last_os_error();
            // SAFETY: 没能取得所有权，只关闭自己的句柄。
            let _ = unsafe { CloseHandle(handle) };
            return Err(err);
        }
        Ok(Self { handle })
    }
}

#[cfg(windows)]
impl Drop for LogLock {
    fn drop(&mut self) {
        // SAFETY: 本守卫在 acquire 取得所有权后独占持有；先释放所有权再关闭句柄。
        unsafe {
            let _ = windows::Win32::System::Threading::ReleaseMutex(self.handle);
            let _ = windows::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

/// 非 Windows 没有命名互斥体；保留单进程安全（`RollingFile` 自己仍有互斥锁）。
#[cfg(not(windows))]
struct LogLock;

#[cfg(not(windows))]
impl LogLock {
    fn acquire(_dir: &Path) -> io::Result<Self> {
        Ok(Self)
    }
}

/// 写入时按字节数滚动的日志写入器。
///
/// env_logger 会在 `Pipe` 外再套一层锁，这里仍保留自己的锁，避免直接调用本 writer
/// 时出现同类并发。每次实际写入都在进程内锁和跨进程 `LogLock` 下重新打开当前
/// `cuter.log`，滚完/写完立即关闭；因此句柄不会跨写入存活，旧进程不可能继续写一个
/// 已被别的进程改名的 `.1`。锁内只做文件 IO，不调用 `log::*`（否则会重入 logger 锁），
/// 失败提示直接用不 panic 的 `writeln!(stderr, …)`。
struct RollingFile {
    state: Mutex<RollingState>,
}

/// 日志文件大小与保留数量限制（打包参数避免 5 个位置参数）。
struct RollingLimits {
    max_bytes: u64,
    keep: u32,
}

struct RollingState {
    dir: PathBuf,
    path: PathBuf,
    max_bytes: u64,
    keep: u32,
}

impl RollingFile {
    /// `file` 只用于打开阶段确认路径可写；后续每次写入都重新打开，不保留这个句柄。
    fn from_file(dir: PathBuf, path: PathBuf, file: File, limits: RollingLimits) -> Self {
        drop(file);
        Self {
            state: Mutex::new(RollingState {
                dir,
                path,
                max_bytes: limits.max_bytes,
                keep: limits.keep,
            }),
        }
    }
}

impl RollingState {
    fn open_append(&self) -> io::Result<File> {
        OpenOptions::new()
            .read(true)
            .create(true)
            .append(true)
            .open(&self.path)
    }

    fn report_rotation_error(&self, err: &io::Error) {
        let _ = writeln!(
            io::stderr(),
            "日志滚动失败（{err}），继续追加到 {} ",
            self.path.display()
        );
    }

    /// 保证滚动成功后立刻有一个新的空 base；失败只影响下一次打开，不影响已写数据。
    fn ensure_base(&self) {
        if let Err(err) = self.open_append() {
            let _ = writeln!(
                io::stderr(),
                "无法重新创建日志文件 {}：{err}",
                self.path.display()
            );
        }
    }

    fn write_record(&self, buf: &[u8]) -> io::Result<usize> {
        // 进程内锁由调用方持有；这里获取跨进程锁，且所有文件句柄只在本作用域内存在。
        let _guard = LogLock::acquire(&self.dir)?;
        let mut file = self.open_append()?;
        let mut attempted_before_write = false;

        if file.metadata().map(|meta| meta.len()).unwrap_or(0) >= self.max_bytes {
            // 先关掉自己的句柄，滚动/加锁都在所有写者已无打开句柄的前提下进行。
            drop(file);
            attempted_before_write = true;
            if let Err(err) = rotate_in(&self.dir, self.max_bytes, self.keep) {
                self.report_rotation_error(&err);
            }
            // 失败时 base 仍是旧文件；成功时这里是全新空文件，都从当前路径重开。
            file = self.open_append()?;
        }

        // 用 write_all 保证一条完整的日志记录不被拆到两个代际；File 无用户态缓冲。
        file.write_all(buf)?;
        let length_after = file.metadata().map(|meta| meta.len()).unwrap_or(0);
        drop(file);

        // 若写前刚滚过（成功或失败），写后不在同一次调用里立即重复滚动；
        // 失败会在下一次写入前重试，成功时新 base 若单条记录就超限也会在下一条前滚动。
        if length_after >= self.max_bytes && !attempted_before_write {
            match rotate_in(&self.dir, self.max_bytes, self.keep) {
                Ok(()) => self.ensure_base(),
                Err(err) => self.report_rotation_error(&err),
            }
        }
        Ok(buf.len())
    }
}

impl std::io::Write for RollingFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.write_record(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        // 每次 write 都在返回前 drop File，数据已经进入系统缓存；没有常驻写缓冲可刷。
        Ok(())
    }
}

/// 同时往两个 logger 里写（控制台 + 文件）。
struct MultiLogger {
    console: Box<dyn log::Log>,
    file: Option<Box<dyn log::Log>>,
}

impl log::Log for MultiLogger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        self.console.enabled(metadata)
    }

    fn log(&self, record: &log::Record<'_>) {
        if !self.console.enabled(record.metadata()) {
            return;
        }
        self.console.log(record);
        if let Some(file) = &self.file {
            file.log(record);
        }
    }

    fn flush(&self) {
        self.console.flush();
        if let Some(file) = &self.file {
            file.flush();
        }
    }
}

/// 打开（必要时先滚动）日志文件。
fn open_log_file() -> Option<(PathBuf, RollingFile)> {
    let dir = log_dir();
    if let Err(err) = std::fs::create_dir_all(&dir) {
        eprintln!("无法创建日志目录 {}：{err}", dir.display());
        return None;
    }
    let path = log_file_path();
    let _lock = match LogLock::acquire(&dir) {
        Ok(lock) => lock,
        Err(err) => {
            eprintln!("无法锁定日志目录 {}：{err}，本次只写控制台", dir.display());
            return None;
        }
    };
    if let Err(err) = rotate_in(&dir, MAX_LOG_BYTES, KEEP_FILES) {
        // 滚动失败不致命：大不了这次继续往同一个文件里追加。
        eprintln!("日志滚动失败（{err}），继续追加到 {} ", path.display());
    }
    match OpenOptions::new().create(true).append(true).open(&path) {
        Ok(file) => {
            let rolling = RollingFile::from_file(
                dir,
                path.clone(),
                file,
                RollingLimits {
                    max_bytes: MAX_LOG_BYTES,
                    keep: KEEP_FILES,
                },
            );
            // `_lock` 到这里才释放；随后构造的 RollingFile 每次写入都会重新取锁并重开文件。
            drop(_lock);
            Some((path, rolling))
        }
        Err(err) => {
            eprintln!("无法写入日志文件 {}：{err}", path.display());
            None
        }
    }
}

/// 超过 `max_bytes` 就把 `cuter.log` 依次后移，最多保留 `keep` 份。
///
/// 单独抽出来是为了能无头测试（用临时目录 + 很小的阈值）。
/// 生产调用方必须持有同一日志目录的 [`LogLock`]；直接调用本函数的测试用独立临时目录。
fn rotate_in(dir: &Path, max_bytes: u64, keep: u32) -> std::io::Result<()> {
    let base = dir.join("cuter.log");
    let size = match std::fs::metadata(&base) {
        Ok(meta) => meta.len(),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => 0,
        Err(err) => return Err(err),
    };
    if size < max_bytes || keep == 0 {
        return Ok(());
    }

    // `keep` 份包含 `cuter.log` 本身。keep=1 表示不保留备份，直接丢掉旧 base；
    // 不能沿用“rename 成 .1”的做法，否则会留下一份阈值之外的 .1。
    if keep == 1 {
        return match std::fs::remove_file(&base) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        };
    }

    // 最老的一份直接删：`keep` 份包含 `cuter.log` 本身。
    // 任何前置删除/重命名失败都必须立即返回：此前代码吞掉错误后仍执行
    // `rename(base, .1)`，会把没能移走的旧 `.1` 直接覆盖掉。
    let oldest = dir.join(format!("cuter.log.{}", keep - 1));
    match std::fs::remove_file(&oldest) {
        Ok(()) => {}
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    for index in (1..keep.saturating_sub(1)).rev() {
        let from = dir.join(format!("cuter.log.{index}"));
        let to = dir.join(format!("cuter.log.{}", index + 1));
        match std::fs::rename(&from, &to) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
    }
    match std::fs::rename(&base, dir.join("cuter.log.1")) {
        Ok(()) => Ok(()),
        // base 在查询之后被外部删掉：没有内容需要保留，视为滚动完成。
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

#[cfg(windows)]
fn show_error_dialog(message: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
    use windows::core::HSTRING;

    let text = HSTRING::from(message);
    let caption = HSTRING::from("Cuter 内部错误");
    // SAFETY: 只是弹一个模态提示框；两个字符串在本调用期间都活着。
    unsafe {
        MessageBoxW(None, &text, &caption, MB_OK | MB_ICONERROR);
    }
}

#[cfg(not(windows))]
fn show_error_dialog(message: &str) {
    eprintln!("{message}");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cuter-log-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        std::fs::create_dir_all(&dir).expect("创建临时目录");
        dir
    }

    #[test]
    fn rotate_is_a_noop_below_the_threshold() {
        let dir = temp_dir("small");
        std::fs::write(dir.join("cuter.log"), b"tiny").unwrap();
        rotate_in(&dir, 1024, 3).unwrap();
        assert!(dir.join("cuter.log").exists());
        assert!(!dir.join("cuter.log.1").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotate_shifts_files_and_drops_the_oldest() {
        let dir = temp_dir("shift");
        std::fs::write(dir.join("cuter.log"), vec![b'a'; 64]).unwrap();
        std::fs::write(dir.join("cuter.log.1"), b"one").unwrap();
        std::fs::write(dir.join("cuter.log.2"), b"two").unwrap();

        // keep = 3 ⇒ 允许 cuter.log / .1 / .2；最老的 .2 会被删掉，.1 变成 .2。
        rotate_in(&dir, 16, 3).unwrap();

        assert!(!dir.join("cuter.log").exists(), "主文件应当被移走");
        assert_eq!(
            std::fs::read(dir.join("cuter.log.1")).unwrap(),
            vec![b'a'; 64]
        );
        assert_eq!(std::fs::read(dir.join("cuter.log.2")).unwrap(), b"one");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotate_creates_the_first_backup_even_without_history() {
        let dir = temp_dir("fresh");
        std::fs::write(dir.join("cuter.log"), vec![b'x'; 32]).unwrap();
        rotate_in(&dir, 8, 3).unwrap();
        assert!(dir.join("cuter.log.1").exists());
        assert!(
            !dir.join("cuter.log.2").exists(),
            "没有历史时不该凭空造出 .2"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotate_keep_one_drops_base_without_leaving_a_backup() {
        let dir = temp_dir("keep-one");
        std::fs::write(dir.join("cuter.log"), vec![b'a'; 16]).unwrap();
        rotate_in(&dir, 8, 1).unwrap();
        assert!(!dir.join("cuter.log").exists());
        assert!(!dir.join("cuter.log.1").exists(), "keep=1 不应遗留 .1");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotate_failure_keeps_previous_generations_untouched() {
        let dir = temp_dir("blocked");
        std::fs::write(dir.join("cuter.log"), b"base").unwrap();
        std::fs::write(dir.join("cuter.log.1"), b"older-one").unwrap();
        // 用同名目录占住最老一代：remove_file 会失败，滚动必须在动 base/.1 前停下。
        std::fs::create_dir(dir.join("cuter.log.2")).unwrap();

        assert!(rotate_in(&dir, 4, 3).is_err());
        assert_eq!(std::fs::read(dir.join("cuter.log")).unwrap(), b"base");
        assert_eq!(
            std::fs::read(dir.join("cuter.log.1")).unwrap(),
            b"older-one",
            "前置步骤失败后绝不能覆盖旧 .1"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rolling_writer_rotates_and_reopens_without_restart() {
        let dir = temp_dir("rolling");
        let path = dir.join("cuter.log");
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .unwrap();
        let mut writer = RollingFile::from_file(
            dir.clone(),
            path.clone(),
            file,
            RollingLimits {
                max_bytes: 8,
                keep: 3,
            },
        );

        std::io::Write::write_all(&mut writer, b"1234").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"1234");

        // 超过阈值：完整写入旧文件后立刻滚到 .1，并重开一个空的主文件。
        std::io::Write::write_all(&mut writer, b"5678").unwrap();
        assert_eq!(std::fs::read(dir.join("cuter.log.1")).unwrap(), b"12345678");
        assert_eq!(std::fs::read(&path).unwrap(), b"");

        std::io::Write::write_all(&mut writer, b"abc").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"abc");
        drop(writer);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rolling_writer_retries_after_a_failed_rotation() {
        let dir = temp_dir("rolling-retry");
        let path = dir.join("cuter.log");
        std::fs::write(&path, b"base").unwrap();
        std::fs::write(dir.join("cuter.log.1"), b"older-one").unwrap();
        std::fs::create_dir(dir.join("cuter.log.2")).unwrap();
        let file = OpenOptions::new().append(true).open(&path).unwrap();
        let mut writer = RollingFile::from_file(
            dir.clone(),
            path.clone(),
            file,
            RollingLimits {
                max_bytes: 4,
                keep: 3,
            },
        );

        // 写前滚动失败：保留句柄重新打开旧 base 继续追加，不丢这条日志、不覆盖 .1。
        std::io::Write::write_all(&mut writer, b"!").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"base!");
        assert_eq!(
            std::fs::read(dir.join("cuter.log.1")).unwrap(),
            b"older-one"
        );

        // 障碍移除后，下一次写入前重试滚动并成功。
        std::fs::remove_dir(dir.join("cuter.log.2")).unwrap();
        std::io::Write::write_all(&mut writer, b"x").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"x");
        assert_eq!(std::fs::read(dir.join("cuter.log.1")).unwrap(), b"base!");
        assert_eq!(
            std::fs::read(dir.join("cuter.log.2")).unwrap(),
            b"older-one"
        );
        drop(writer);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// GUI 与 CLI 同时写同一个日志目录：两个独立 writer 各自反复打开当前 base，
    /// 跨进程锁串行化“检查阈值 → 滚动 → 写入 → 关闭”。总写入刚好两个阈值，
    /// 因此任何一条都不能丢，也不能被写进错误的代际。
    #[test]
    fn concurrent_writers_share_generations_without_losing_or_misplacing_records() {
        let dir = temp_dir("multi-writer");
        let path = dir.join("cuter.log");
        let max_bytes = 40u64;
        let keep = 3u32;

        let spawn_writer = |prefix: &'static str| {
            let dir = dir.clone();
            let path = path.clone();
            std::thread::spawn(move || {
                let file = OpenOptions::new()
                    .read(true)
                    .create(true)
                    .append(true)
                    .open(&path)
                    .unwrap();
                let mut writer =
                    RollingFile::from_file(dir, path, file, RollingLimits { max_bytes, keep });
                for index in 0..8u32 {
                    // 每条记录固定 5 字节；8 条正好 40 字节，等于一个阈值。
                    let line = format!("{prefix}{index:03}\n");
                    assert_eq!(line.len(), 5);
                    std::io::Write::write_all(&mut writer, line.as_bytes()).unwrap();
                }
            })
        };
        let writer_a = spawn_writer("A");
        let writer_b = spawn_writer("B");
        writer_a.join().expect("writer A 不应 panic");
        writer_b.join().expect("writer B 不应 panic");

        let mut combined = Vec::new();
        let mut sizes = Vec::new();
        for name in ["cuter.log.2", "cuter.log.1", "cuter.log"] {
            let bytes = std::fs::read(dir.join(name)).unwrap_or_default();
            sizes.push((name, bytes.len()));
            combined.extend_from_slice(&bytes);
        }
        let mut actual: Vec<String> = String::from_utf8(combined)
            .expect("每个代际都应是完整 UTF-8 记录")
            .lines()
            .map(str::to_owned)
            .collect();
        let mut expected: Vec<String> = (0..8u32)
            .flat_map(|index| [format!("A{index:03}"), format!("B{index:03}")])
            .collect();
        actual.sort();
        expected.sort();
        assert_eq!(
            actual, expected,
            "总写入 80 字节、上限 40、保留 3 代：两个代际都应完整保留，合计不能少行或错代"
        );
        assert!(
            sizes
                .iter()
                .any(|(name, size)| *name == "cuter.log.1" && *size == 40),
            "第一代应恰好是一个完整阈值：{sizes:?}"
        );
        assert!(
            sizes
                .iter()
                .any(|(name, size)| *name == "cuter.log.2" && *size == 40),
            "第二代应恰好是一个完整阈值：{sizes:?}"
        );
        assert!(
            sizes
                .iter()
                .any(|(name, size)| *name == "cuter.log" && *size == 0),
            "滚完应重开空 base：{sizes:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_file_path_lives_next_to_the_config() {
        assert_eq!(log_dir(), Config::config_dir().join("logs"));
        assert_eq!(log_file_path().file_name().unwrap(), "cuter.log");
    }

    /// hook 只负责"留现场"，绝不能把 panic 吃掉（否则 `catch_unwind`、
    /// 测试框架、以及 `panic = "abort"` 之外的所有恢复逻辑都会失效）。
    #[test]
    fn panic_hook_does_not_swallow_panics() {
        install_panic_hook();
        let caught = std::panic::catch_unwind(|| panic!("故意 panic：验证 hook 不吞异常"));
        assert!(caught.is_err(), "panic 必须继续传播");
    }
}
