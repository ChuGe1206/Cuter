//! 单实例守卫。
//!
//! ## 为什么必须有
//!
//! 全局热键是**进程独占**的资源。第二个实例注册不上它（`RegisterHotKey` 直接失败），
//! 于是用户看到的现象是「按了 `Alt+S`，遮罩永远不出现」——因为热键进了**旧实例**。
//! `docs/HANDOFF.md` 5.1 把这个坑记在测试注意事项里，但它同样是**用户会遇到的真实问题**：
//! 用户双击两次图标，或从「开始」菜单点第二次，就多了一个什么都做不了的实例。
//!
//! ## 怎么做
//!
//! 1. **命名互斥体**：`Local\cuter-single-<user>`。`CreateMutexW` 返回
//!    `ERROR_ALREADY_EXISTS` 说明已经有实例；
//! 2. **命名信号量**：每个请求（显示窗口 / 框选截图 / 贴图）一个可计数信号量
//!    `Local\cuter-req-<请求>-<user>`。第一个实例创建它们，后来的实例
//!    `OpenSemaphoreW` + `ReleaseSemaphore` 给对应计数加一，然后自己退出。
//!    信号量不会像自动重置事件那样把连续两次 SetEvent 合并成一次，因此连续两次
//!    `--toggle-pins` / `--next-pin-group` 也会产生两次可取出的请求；
//! 3. 第一个实例在 `logic()` 里用超时为 0 的 `WaitForSingleObject` 非阻塞轮询，
//!    起了 waker 线程后则由线程消费信号量并把计数累加到 pending，`take_request`
//!    原子递减对应计数；所以不需要管道（管道要么多一个线程，要么多几个 feature）。
//!
//! 选**信号量**而不是**管道**的理由很实际：管道要 `Win32_System_Pipes`（外加它签名里
//! 引用的 `Win32_System_IO` / `Win32_Storage_FileSystem`）三个 feature、一个后台线程、
//! 以及 `ConnectNamedPipe` 的阻塞语义；而信号量只用已经在用的 `Win32_System_Threading`。
//!
//! ## 什么情况**不**参与
//!
//! 无界面子命令（`--full` / `--monitor` / `--region` / `--list-monitors`）**不做**单实例
//! 检查：它们本来就是可以并行的一次性任务，挡住它们只会让脚本莫名其妙地失败。
//! 守卫只在 `run_gui` 里生效。
//!
//! ## `Local\` 与用户名的意义
//!
//! `Local\` 让对象只在本登录会话里可见（多用户 / 远程桌面下互不干扰）；
//! 名字里再带上用户名，是为了避免同一台机器上不同用户的实例互相抢请求。
//! 用户名会被过滤成 ASCII 字母数字，避免命名对象里出现奇怪字符。

use std::time::Duration;

/// 后来的实例要转达给第一个实例的请求。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activation {
    /// 用户又启动了一次：把设置窗口拿出来。
    Show,
    /// `cuter --capture`：开始框选截图。
    Capture,
    /// `cuter --pin`：把剪贴板图片贴到屏幕上。
    Pin,
    /// `cuter --history`：打开截图历史面板。
    History,
    /// `cuter --tray-menu`：打开自绘的托盘菜单面板。
    TrayMenu,
    /// `cuter --about`：把设置窗口切到「关于」页并显示。
    About,
    /// `cuter --toggle-pins`：隐藏 / 显示当前组的贴图。
    TogglePins,
    /// `cuter --next-pin-group`：切到下一个贴图分组。
    NextPinGroup,
    /// `cuter --clear-pin-click-through`：取消所有贴图的鼠标穿透（和托盘菜单那一项同一个处理函数）。
    ClearPinClickThrough,
}

impl Activation {
    /// 全部请求（顺序即轮询顺序）。
    pub const ALL: [Self; 9] = [
        Self::Show,
        Self::Capture,
        Self::Pin,
        Self::History,
        Self::TrayMenu,
        Self::About,
        Self::TogglePins,
        Self::NextPinGroup,
        Self::ClearPinClickThrough,
    ];

    /// 命名信号量里用的英文短名。
    #[must_use]
    pub fn slug(self) -> &'static str {
        match self {
            Self::Show => "show",
            Self::Capture => "capture",
            Self::Pin => "pin",
            Self::History => "history",
            Self::TrayMenu => "tray-menu",
            Self::About => "about",
            Self::TogglePins => "toggle-pins",
            Self::NextPinGroup => "next-pin-group",
            Self::ClearPinClickThrough => "clear-pin-click-through",
        }
    }
}

/// `acquire` 的结果。
#[derive(Debug)]
pub enum Acquire {
    /// 本进程是唯一实例，守卫必须活到进程结束。
    First(Guard),
    /// 已经有实例在跑：调用方应当转发请求后退出。
    AlreadyRunning,
    /// 内核对象创建失败（罕见）。调用方应当**照常启动**，只是没有单实例保护——
    /// 宁可多开一个实例，也不能因为创建不了互斥体就不让用户用。
    Unavailable(String),
}

/// 把环境里的用户名过滤成可用作内核对象名的 ASCII 串。
fn tag_from(raw: &str) -> String {
    let tag: String = raw.chars().filter(char::is_ascii_alphanumeric).collect();
    if tag.is_empty() {
        "default".to_owned()
    } else {
        tag
    }
}

fn user_tag() -> String {
    tag_from(&std::env::var("USERNAME").unwrap_or_default())
}

fn mutex_name(tag: &str) -> String {
    format!("Local\\cuter-single-{tag}")
}

fn request_name(tag: &str, request: Activation) -> String {
    format!("Local\\cuter-req-{}-{tag}", request.slug())
}

/// 转发请求时等待第一个实例把事件建出来的最长时间。
///
/// 竞态是真实存在的：第二个实例可能在第一个实例刚 `CreateMutexW` 完、还没建事件
/// 的时候启动。2 秒足够覆盖一次正常的冷启动。
#[cfg(windows)]
const FORWARD_TIMEOUT: Duration = Duration::from_secs(2);
#[cfg(windows)]
const FORWARD_RETRY: Duration = Duration::from_millis(100);

/// 关闭本模块拥有的内核句柄。
///
/// 句柄有效时 `CloseHandle` 不会失败；清理 / 析构路径里若真的失败也无从补救，
/// 因此记一条 debug 日志后继续。
#[cfg(windows)]
fn close_handle(handle: windows::Win32::Foundation::HANDLE) {
    // SAFETY: 调用方传入的是本模块拥有的有效句柄，且只关闭一次。
    if let Err(err) = unsafe { windows::Win32::Foundation::CloseHandle(handle) } {
        log::debug!("关闭单实例内核句柄失败：{err}");
    }
}

/// 守卫与 waker 线程共享的等待资源。
///
/// 句柄只在这里拥有并最终在这里关闭；线程通过 `Arc<WakerShared>` 保持这些数值有效，
/// `Guard::drop` 会先置停止位并 join，因此不会出现“关闭一个仍有线程在 Wait 的句柄”。
#[cfg(windows)]
#[derive(Debug)]
struct WakerShared {
    semaphore_handles: [isize; Activation::ALL.len()],
    stop_handle: isize,
    /// 每种请求的待处理计数（下标对应 `Activation::ALL`）。
    pending: [std::sync::atomic::AtomicU32; Activation::ALL.len()],
    /// 是否已经起了等待线程。起了之后事件由它消费，`take_request` 改读 `pending`。
    watched: std::sync::atomic::AtomicBool,
    /// Guard 正在销毁：在回调闸门内置位后，waker 不得再调用 `post`。
    stopped: std::sync::atomic::AtomicBool,
    /// 串行化“停止置位”与“检查未停止后调用回调”，关闭检查/调用之间的竞态。
    callback_gate: std::sync::Mutex<()>,
}

#[cfg(windows)]
impl Drop for WakerShared {
    fn drop(&mut self) {
        // 这些句柄由 WakerShared 独占拥有；Guard::drop 已 join waker 线程，
        // 且最后一个 Arc 在这里析构，不会再有人等待这些句柄。
        for raw in self
            .semaphore_handles
            .iter()
            .copied()
            .chain(std::iter::once(self.stop_handle))
        {
            close_handle(windows::Win32::Foundation::HANDLE(
                raw as *mut core::ffi::c_void,
            ));
        }
    }
}

// ---------------------------------------------------------------------------
// Windows 实现
// ---------------------------------------------------------------------------

#[cfg(windows)]
mod imp {
    use super::{
        Acquire, Activation, FORWARD_RETRY, FORWARD_TIMEOUT, Guard, WakerShared, close_handle,
        mutex_name, request_name,
    };
    use std::sync::atomic::Ordering;
    use std::time::Instant;
    use windows::Win32::Foundation::{
        ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, CreateMutexW, CreateSemaphoreW, OpenSemaphoreW, ReleaseSemaphore,
        SEMAPHORE_MODIFY_STATE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
    };
    use windows::core::PCWSTR;

    /// 转成以 NUL 结尾的 UTF-16（Win32 的 `LPCWSTR`）。
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// 创建并持有命名互斥体。
    ///
    /// `Ok(None)` 表示已有实例在跑；`Err` 是创建失败。
    fn acquire_mutex(tag: &str) -> Result<Option<HANDLE>, String> {
        let name = wide(&mutex_name(tag));
        // SAFETY: name 是以 NUL 结尾的 UTF-16；要求初始所有权，失败时返回 Err。
        let mutex = match unsafe { CreateMutexW(None, true, PCWSTR(name.as_ptr())) } {
            Ok(handle) => handle,
            Err(err) => return Err(fill!(tr!("创建互斥体失败：{}"), err)),
        };
        // 必须紧接着读：任何其它 Win32 调用都会覆盖 last error
        // SAFETY: GetLastError 无参数、无副作用，只读当前线程的错误码。
        let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if existed {
            // 「已存在」不等于「有人在跑」：上一个实例可能是崩溃退出的，
            // 那时互斥体对象还在、但已经没人持有。官方信号是 WAIT_ABANDONED
            // （持有者没释放就死了），此时我们自己接管。
            // SAFETY: mutex 刚由本函数创建，等待 0 毫秒只查询所有权。
            let state = unsafe { WaitForSingleObject(mutex, 0) };
            if state != WAIT_OBJECT_0 && state != WAIT_ABANDONED {
                close_handle(mutex);
                return Ok(None);
            }
        }
        Ok(Some(mutex))
    }

    /// 创建全部请求信号量；失败时先关闭已经创建的那些。
    fn create_semaphores(tag: &str) -> Result<[HANDLE; Activation::ALL.len()], String> {
        let mut semaphores = [HANDLE::default(); Activation::ALL.len()];
        for (index, request) in Activation::ALL.iter().enumerate() {
            let name = wide(&request_name(tag, *request));
            // 初始计数 0、最大 i32::MAX：每次转发 ReleaseSemaphore(+1)，等待者
            // 每消费一次 -1。与自动重置事件不同，连续多次转发不会合并。
            // SAFETY: 名字是以 NUL 结尾的 UTF-16；无安全属性。
            match unsafe { CreateSemaphoreW(None, 0, i32::MAX, PCWSTR(name.as_ptr())) } {
                Ok(handle) => semaphores[index] = handle,
                Err(err) => {
                    for handle in semaphores.iter().take(index) {
                        close_handle(*handle);
                    }
                    return Err(fill!(tr!("创建请求信号量失败：{}"), err));
                }
            }
        }
        Ok(semaphores)
    }

    /// 创建手动重置的停止事件：Guard 析构时置位，让 waker 从无限等待中退出。
    fn create_stop_event() -> Result<HANDLE, String> {
        // SAFETY: 无名字、无安全属性，初始无信号；成功返回的句柄由 WakerShared 拥有。
        unsafe { CreateEventW(None, true, false, None) }
            .map_err(|err| fill!(tr!("创建停止事件失败：{}"), err))
    }

    /// 把共享的 `isize` 句柄还原成 waker 线程中使用的 `HANDLE`。
    ///
    /// `HANDLE` 是 `*mut c_void`，不是 `Send`；线程里从共享的 `isize` 重建，
    /// 但所有权仍由 WakerShared 的引用计数保证。
    fn waker_handles(shared: &WakerShared) -> Vec<HANDLE> {
        shared
            .semaphore_handles
            .iter()
            .copied()
            .chain(std::iter::once(shared.stop_handle))
            .map(|value| HANDLE(value as *mut core::ffi::c_void))
            .collect()
    }

    /// 记下一个待处理请求并回调唤醒 UI。
    ///
    /// 返回 `false` 表示已经收到停止信号，等待线程应当退出。
    fn consume_request(
        shared: &WakerShared,
        index: usize,
        post: &(dyn Fn() + Send + Sync),
    ) -> bool {
        // 与 Guard 的停止协议串行：若停止已经置位，不再记录/回调；
        // 若回调已开始，Guard 会等它返回后才置 stopped。
        let gate = shared
            .callback_gate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if shared.stopped.load(Ordering::SeqCst) {
            return false;
        }
        // WaitForMultipleObjects 已经从对应信号量消费了一个计数；这里把
        // 该请求的待处理数量加一，take_request 每取出一次减一。
        // u32 足够承载实际可能积压的 UI 请求量（远大于信号量单次容量）。
        shared.pending[index].fetch_add(1, Ordering::SeqCst);
        if shared.watched.load(Ordering::SeqCst) {
            post();
        }
        drop(gate);
        true
    }

    /// 等待线程主体：消费到请求信号量就唤醒 UI；停止事件或等待失败则退出。
    fn run_waker(
        thread_shared: std::sync::Arc<WakerShared>,
        post: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) {
        let handles = waker_handles(&thread_shared);
        let request_count = thread_shared.semaphore_handles.len();
        loop {
            // SAFETY: `handles` 是栈上的有效数组，其底层句柄由
            // `thread_shared` 的 Arc 保持存活；本线程退出前 Guard 的
            // Drop 不会释放最后一个 Arc。
            let state = unsafe { WaitForMultipleObjects(&handles, false, u32::MAX) };
            let index = state.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
            if index >= request_count {
                // stop 事件（下标 == request_count）或 WAIT_FAILED：退出。
                break;
            }
            if !consume_request(&thread_shared, index, post.as_ref()) {
                break;
            }
        }
    }

    impl Guard {
        /// 用给定的命名后缀尝试拿到守卫。
        ///
        /// `tag` 是一个参数而不是直接读环境变量，是为了让测试能用**独立的命名对象**
        /// 跑——否则测试会和用户桌面上正在运行的 Cuter 抢同一个互斥体。
        pub(super) fn acquire_with(tag: &str) -> Acquire {
            let mutex = match acquire_mutex(tag) {
                Ok(Some(mutex)) => mutex,
                Ok(None) => return Acquire::AlreadyRunning,
                Err(err) => return Acquire::Unavailable(err),
            };
            let semaphores = match create_semaphores(tag) {
                Ok(semaphores) => semaphores,
                Err(err) => {
                    close_handle(mutex);
                    return Acquire::Unavailable(err);
                }
            };
            let stop = match create_stop_event() {
                Ok(stop) => stop,
                Err(err) => {
                    for handle in semaphores.iter().copied() {
                        close_handle(handle);
                    }
                    close_handle(mutex);
                    return Acquire::Unavailable(err);
                }
            };
            let semaphore_handles: [isize; Activation::ALL.len()] =
                std::array::from_fn(|index| semaphores[index].0 as isize);

            Acquire::First(Guard {
                mutex,
                shared: std::sync::Arc::new(WakerShared {
                    semaphore_handles,
                    stop_handle: stop.0 as isize,
                    pending: std::array::from_fn(|_| std::sync::atomic::AtomicU32::new(0)),
                    watched: std::sync::atomic::AtomicBool::new(false),
                    stopped: std::sync::atomic::AtomicBool::new(false),
                    callback_gate: std::sync::Mutex::new(()),
                }),
                worker: std::sync::Mutex::new(None),
            })
        }

        /// 起一个等待线程：任何一个请求事件亮起来，就把 UI 线程**立刻**叫醒。
        ///
        /// 没有它的话，外部请求（`cuter --pin` 这类走单实例通道的）只能等主循环下一次
        /// 轮询；而待命心跳最长退到 4 s，于是"点一下要等好几秒"（`pin_groups_e2e`
        /// 就是这么暴露出来的）。线程本身只做 `WaitForMultipleObjects` + 一次投递，
        /// 不画界面，也不占 GPU。
        pub(super) fn spawn_waker_impl<F>(&self, post: F)
        where
            F: Fn() + Send + Sync + 'static,
        {
            let mut worker = self
                .worker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // 只该起一条线程；重复调用不再额外泄漏线程。
            if worker.is_some() {
                return;
            }
            let shared = std::sync::Arc::clone(&self.shared);
            let post: std::sync::Arc<dyn Fn() + Send + Sync> = std::sync::Arc::new(post);
            shared.watched.store(true, Ordering::SeqCst);
            let thread_shared = std::sync::Arc::clone(&shared);
            let spawned = std::thread::Builder::new()
                .name("cuter-single-waker".to_owned())
                .spawn(move || run_waker(thread_shared, post));
            match spawned {
                Ok(handle) => *worker = Some(handle),
                Err(err) => {
                    // 线程都没起来：退回 `take_request` 的直接等待路径，别把自己
                    // 标记成“由不存在的 waker 消费 pending”。
                    shared.watched.store(false, Ordering::SeqCst);
                    log::warn!("启动单实例请求等待线程失败：{err}");
                }
            }
        }

        /// 非阻塞地取出一个待处理请求。
        pub(super) fn take_request_with(&self) -> Option<Activation> {
            // 起了等待线程之后，信号量由它消费，这里改读它记下的每类计数。
            if self.shared.watched.load(Ordering::SeqCst) {
                for (index, request) in Activation::ALL.iter().enumerate() {
                    // 仅当计数 > 0 时原子减一；不能用 load 后再减的竞态写法。
                    let pending = &self.shared.pending[index];
                    let mut count = pending.load(Ordering::SeqCst);
                    while count > 0 {
                        match pending.compare_exchange(
                            count,
                            count - 1,
                            Ordering::SeqCst,
                            Ordering::SeqCst,
                        ) {
                            Ok(_) => return Some(*request),
                            Err(actual) => count = actual,
                        }
                    }
                }
                return None;
            }
            for (index, request) in Activation::ALL.iter().enumerate() {
                let handle = windows::Win32::Foundation::HANDLE(
                    self.shared.semaphore_handles[index] as *mut core::ffi::c_void,
                );
                // SAFETY: 句柄由 CreateSemaphoreW 创建并活到 Guard 析构；
                // 超时 0：有计数时消费一个并成功，否则不等待。
                if unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0 {
                    return Some(*request);
                }
            }
            None
        }

        pub(super) fn spawn_waker_with<F>(&self, post: F)
        where
            F: Fn() + Send + Sync + 'static,
        {
            self.spawn_waker_impl(post);
        }

        pub(super) fn forward_with(tag: &str, request: Activation) -> bool {
            let name = wide(&request_name(tag, request));
            let deadline = Instant::now() + FORWARD_TIMEOUT;
            loop {
                // SAFETY: name 是以 NUL 结尾的 UTF-16；只需要释放计数权限。
                match unsafe {
                    OpenSemaphoreW(SEMAPHORE_MODIFY_STATE, false, PCWSTR(name.as_ptr()))
                } {
                    Ok(semaphore) => {
                        // SAFETY: 句柄来自 OpenSemaphoreW，每次调用给该请求计数加一。
                        let signaled = unsafe { ReleaseSemaphore(semaphore, 1, None) }.is_ok();
                        // 我们自己打开的句柄，自己关闭。
                        close_handle(semaphore);
                        return signaled;
                    }
                    Err(_) if Instant::now() < deadline => {
                        std::thread::sleep(FORWARD_RETRY);
                    }
                    Err(_) => return false,
                }
            }
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            // 1. 在回调闸门内置停止位，再点亮停止事件。
            //    若 waker 正在 post，这里等它返回；返回后它再也拿不到闸门，
            //    因而不会在停止之后重新进入回调。
            {
                let _gate = self
                    .shared
                    .callback_gate
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                self.shared.stopped.store(true, Ordering::SeqCst);
                let stop = windows::Win32::Foundation::HANDLE(
                    self.shared.stop_handle as *mut core::ffi::c_void,
                );
                // SAFETY: stop 句柄由 self.shared 拥有，此处仅置信号；即使 waker
                // 从未启动，手动重置事件置位也无副作用。
                if let Err(err) = unsafe { SetEvent(stop) } {
                    log::warn!("置位单实例停止事件失败：{err}");
                }
            }

            // 2. 先取出 JoinHandle、释放 worker 锁，再等待线程真正退出。
            //    waker 线程自己持有 shared 的 Arc，因此它在退出前一直有效。
            let worker = self
                .worker
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let Some(worker) = worker
                && let Err(err) = worker.join()
            {
                log::warn!("单实例请求等待线程异常退出：{err:?}");
            }

            // 3. waker 已退出，才关互斥体；事件/停止句柄由最后一个 WakerShared
            //    Arc 在该线程退出后（或字段析构时）统一关闭。
            // mutex 只在这里关闭一次。
            close_handle(self.mutex);
        }
    }
}

// ---------------------------------------------------------------------------
// 非 Windows 占位
// ---------------------------------------------------------------------------

#[cfg(not(windows))]
mod imp {
    use super::{Acquire, Activation, Guard};

    impl Guard {
        pub(super) fn acquire_with(_tag: &str) -> Acquire {
            Acquire::First(Guard)
        }

        pub(super) fn take_request_with(&self) -> Option<Activation> {
            None
        }

        /// 非 Windows 没有跨进程事件，等待线程也就无从谈起。
        pub(super) fn spawn_waker_impl<F>(&self, _post: F)
        where
            F: Fn() + Send + Sync + 'static,
        {
        }

        pub(super) fn forward_with(_tag: &str, _request: Activation) -> bool {
            false
        }
    }
}

/// 单实例守卫。持有它 = 本进程是唯一实例。
#[cfg(windows)]
pub struct Guard {
    mutex: windows::Win32::Foundation::HANDLE,
    /// 请求事件、停止事件、待处理位及回调闸门；Guard 和 waker 线程共同持有。
    shared: std::sync::Arc<WakerShared>,
    /// 等待线程的 JoinHandle；`spawn_waker` 只设置一次，`Drop` 取出并 join。
    worker: std::sync::Mutex<Option<std::thread::JoinHandle<()>>>,
}

#[cfg(windows)]
impl std::fmt::Debug for Guard {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Guard")
            .field(
                "watched",
                &self
                    .shared
                    .watched
                    .load(std::sync::atomic::Ordering::Relaxed),
            )
            .finish_non_exhaustive()
    }
}

/// 单实例守卫（非 Windows 平台的占位：不支持跨进程转发）。
#[cfg(not(windows))]
#[derive(Debug)]
pub struct Guard;

impl Guard {
    /// 尝试成为唯一实例。
    #[must_use]
    pub fn acquire() -> Acquire {
        Self::acquire_with(&user_tag())
    }

    /// 是否有别的实例转达过请求（非阻塞）。
    #[must_use]
    pub fn take_request(&self) -> Option<Activation> {
        self.take_request_with()
    }

    /// 起一个等待线程：有人转发请求时，先把它记下，再调用 `post` 把 UI 捅醒。
    ///
    /// 只该调一次；重复调用会被忽略。`Guard` 析构时会先置停止位并 join 该线程，
    /// 停止之后不会再调用 `post`。
    pub fn spawn_waker<F>(&self, post: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        self.spawn_waker_with(post);
    }

    /// 把请求发给已经在跑的实例。返回是否送达。
    #[must_use]
    pub fn forward(request: Activation) -> bool {
        Self::forward_with(&user_tag(), request)
    }
}

/// 等待一个请求到达的便利函数（只给测试用：生产代码在 `logic()` 里轮询）。
#[cfg(test)]
fn wait_for_request(guard: &Guard, timeout: Duration) -> Option<Activation> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if let Some(request) = guard.take_request() {
            return Some(request);
        }
        if std::time::Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// 每个测试用自己的命名对象，避免互相抢，也避免和桌面上真正在跑的 Cuter 抢。
    fn unique_tag() -> String {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        format!(
            "test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        )
    }

    #[test]
    fn tag_is_sanitized_for_kernel_object_names() {
        assert_eq!(tag_from("ChuGe"), "ChuGe");
        assert_eq!(tag_from(r"DOMAIN\chu ge"), "DOMAINchuge");
        assert_eq!(tag_from("中文用户"), "default", "全是非 ASCII 时必须有兜底");
        assert_eq!(tag_from(""), "default");
    }

    #[test]
    fn kernel_object_names_are_distinct_and_scoped() {
        let tag = "alice";
        assert_eq!(mutex_name(tag), r"Local\cuter-single-alice");
        assert_eq!(Activation::ALL.len(), 9);
        let mut names = std::collections::HashSet::new();
        for request in Activation::ALL {
            let name = request_name(tag, request);
            assert!(name.starts_with(r"Local\cuter-req-"), "{name}");
            assert!(name.ends_with("-alice"), "{name}");
            assert!(names.insert(name), "每个激活请求都必须有独立的命名对象");
        }
        assert_eq!(Activation::About.slug(), "about");
    }

    /// 真实内核对象上的闭环：拿到守卫 → 转发 → 读回。
    ///
    /// 这条测试只有 Windows 上有意义（其它平台是占位实现），但它是整套机制里
    /// 唯一能证明「转发真的能送达」的东西——`forward` 走的是独立的 `OpenSemaphoreW`，
    /// 和守卫里的句柄不是同一个。
    #[test]
    #[cfg(windows)]
    fn a_forwarded_request_reaches_the_first_instance_exactly_once() {
        let tag = unique_tag();
        let Acquire::First(guard) = Guard::acquire_with(&tag) else {
            panic!("测试用的独立命名对象不应该被别人占用");
        };
        assert_eq!(guard.take_request(), None, "刚创建时不该有请求");

        assert!(
            Guard::forward_with(&tag, Activation::Capture),
            "转发应当送达"
        );
        assert_eq!(
            wait_for_request(&guard, Duration::from_secs(2)),
            Some(Activation::Capture)
        );
        // 信号量计数：读过一次就消费掉那一次计数，没有新转发时不应重复触发。
        assert_eq!(guard.take_request(), None, "一次转发只能取出一条请求");

        assert!(Guard::forward_with(&tag, Activation::Pin));
        assert_eq!(
            wait_for_request(&guard, Duration::from_secs(2)),
            Some(Activation::Pin)
        );
    }

    /// 没人监听时转发必须**如实失败**，而不是假装成功。
    #[test]
    #[cfg(windows)]
    fn forwarding_without_a_listener_reports_failure() {
        let tag = unique_tag();
        assert!(!Guard::forward_with(&tag, Activation::Show));
    }

    /// APP-086：同名请求连续转发多次，每次都必须单独取回；不能用会自动合并的
    /// 自动重置事件或位图。先验证最直接的 `take_request`（未起 waker）路径。
    #[test]
    #[cfg(windows)]
    fn repeated_forwarded_requests_are_counted_without_waker() {
        let tag = unique_tag();
        let Acquire::First(guard) = Guard::acquire_with(&tag) else {
            panic!("测试用的独立命名对象不应该被别人占用");
        };
        for _ in 0..3 {
            assert!(Guard::forward_with(&tag, Activation::TogglePins));
        }
        for _ in 0..2 {
            assert!(Guard::forward_with(&tag, Activation::NextPinGroup));
        }
        // ALL 的轮询顺序是 TogglePins 在 NextPinGroup 之前；同类型计数各自保留。
        for expected in [
            Activation::TogglePins,
            Activation::TogglePins,
            Activation::TogglePins,
            Activation::NextPinGroup,
            Activation::NextPinGroup,
        ] {
            assert_eq!(guard.take_request(), Some(expected));
        }
        assert_eq!(guard.take_request(), None, "消费完五次转发后不应再有余量");
    }

    /// APP-086：waker 线程消费信号量后必须把次数累加到 pending，take_request
    /// 原子递减。连续快速的双击/切换，每一次都要能取回。
    #[test]
    #[cfg(windows)]
    fn repeated_requests_survive_waker_pending_counts() {
        let tag = unique_tag();
        let Acquire::First(guard) = Guard::acquire_with(&tag) else {
            panic!("测试用的独立命名对象不应该被别人占用");
        };
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls_in_callback = std::sync::Arc::clone(&calls);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        guard.spawn_waker(move || {
            calls_in_callback.fetch_add(1, Ordering::SeqCst);
            let _ = entered_tx.send(());
        });

        for _ in 0..4 {
            assert!(Guard::forward_with(&tag, Activation::TogglePins));
        }
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("waker 应已消费信号量并调用 post");
        for _ in 0..4 {
            assert_eq!(
                wait_for_request(&guard, Duration::from_secs(2)),
                Some(Activation::TogglePins),
                "连发的同类型请求必须逐条保留"
            );
        }
        assert!(
            calls.load(Ordering::SeqCst) >= 1,
            "waker 应已消费信号量并尝试唤醒 UI"
        );
        assert_eq!(guard.take_request(), None);
    }

    /// waker 线程应把请求记入 pending、回调 UI，并在 Guard 析构时停止/join；
    /// 停止后不再回调，原命名对象也能被下一任实例重新创建。
    #[test]
    #[cfg(windows)]
    fn waker_stops_after_guard_drop_and_releases_its_objects() {
        let tag = unique_tag();
        let Acquire::First(guard) = Guard::acquire_with(&tag) else {
            panic!("测试用的独立命名对象不应该被别人占用");
        };
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls_in_callback = std::sync::Arc::clone(&calls);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        guard.spawn_waker(move || {
            calls_in_callback.fetch_add(1, Ordering::SeqCst);
            let _ = entered_tx.send(());
        });
        // 重复调用不应多起线程（也不应替换/泄漏已有 JoinHandle）。
        guard.spawn_waker(|| {});

        assert!(Guard::forward_with(&tag, Activation::Pin));
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("waker 应尽快调用 post");
        assert_eq!(
            wait_for_request(&guard, Duration::from_secs(2)),
            Some(Activation::Pin)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        drop(guard);
        assert_eq!(calls.load(Ordering::SeqCst), 1, "停止后不应再调用 post");
        assert!(
            entered_rx.try_recv().is_err(),
            "Guard 析构后不应再有新的回调"
        );
        assert!(!Guard::forward_with(&tag, Activation::Pin));

        // 句柄已随 WakerShared 的最后一个 Arc 关闭，互斥体也已释放：可重新接管。
        let Acquire::First(next) = Guard::acquire_with(&tag) else {
            panic!("Guard 析构后应释放单实例对象");
        };
        assert_eq!(next.take_request(), None);
    }

    /// 回调正在执行时析构 Guard：Drop 要等回调返回后才置 stopped，不能先关闭
    /// 线程正在等待的句柄；之后 waker 才能看到停止事件退出。
    #[test]
    #[cfg(windows)]
    fn guard_drop_waits_for_inflight_callback_and_does_not_post_again() {
        let tag = unique_tag();
        let Acquire::First(guard) = Guard::acquire_with(&tag) else {
            panic!("测试用的独立命名对象不应该被别人占用");
        };
        let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls_in_callback = std::sync::Arc::clone(&calls);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let release_rx = std::sync::Arc::new(std::sync::Mutex::new(release_rx));
        guard.spawn_waker(move || {
            calls_in_callback.fetch_add(1, Ordering::SeqCst);
            let _ = entered_tx.send(());
            let _ = release_rx
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .recv();
        });

        assert!(Guard::forward_with(&tag, Activation::Capture));
        entered_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("waker 应进入回调");

        let releaser = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(60));
            let _ = release_tx.send(());
        });
        // 若 Drop 不等待回调/不 join，这里会直接返回并关闭仍在使用的句柄。
        drop(guard);
        releaser.join().expect("释放回调的线程不应 panic");

        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(entered_rx.try_recv().is_err());
    }
}
