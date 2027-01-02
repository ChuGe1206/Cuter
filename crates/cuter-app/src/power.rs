//! 休眠/唤醒保护：OpenGL/WGL 上下文在系统休眠和显卡重置后会失效，eframe/glow 的
//! `make_current().unwrap()` 会在后台直接 panic。这里用 Windows 电源回调在休眠前
//! 主动退出旧渲染进程，由预先启动的轻量守护进程在唤醒后拉起全新的托盘实例。

use std::process::{Command, ExitCode, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::Duration;

fn test_suspend_ms() -> Option<u64> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var("CUTER_TEST_POWER_SUSPEND_AFTER_MS")
        .ok()
        .and_then(|ms| ms.parse::<u64>().ok())
}

#[cfg(windows)]
fn helper_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    if pid == 0 {
        return false;
    }
    let Ok(handle) = (unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            false,
            pid,
        )
    }) else {
        return false;
    };
    let alive = unsafe { WaitForSingleObject(handle, 0) }.0 != 0;
    let _ = unsafe { CloseHandle(handle) };
    alive
}

#[cfg(windows)]
fn register_notifications(tx: mpsc::Sender<u32>) -> bool {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Power::{
        DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, PowerRegisterSuspendResumeNotification,
    };
    use windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_CALLBACK;

    unsafe extern "system" fn callback(
        context: *const core::ffi::c_void,
        kind: u32,
        _setting: *const core::ffi::c_void,
    ) -> u32 {
        if !context.is_null() {
            // SAFETY: context 是我们 leak 出来的 Sender，生命周期覆盖整个进程。
            let sender = unsafe { &*(context as *const mpsc::Sender<u32>) };
            let _ = sender.send(kind);
        }
        0
    }

    // 回调只能带一个裸指针：把 Sender 和参数结构都故意泄漏，直到进程退出。
    let sender = Box::leak(Box::new(tx)) as *mut mpsc::Sender<u32> as *mut core::ffi::c_void;
    let parameters = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
        Callback: Some(callback),
        Context: sender,
    }));
    let mut handle: *mut core::ffi::c_void = std::ptr::null_mut();
    // SAFETY: parameters 在进程整个生命周期内有效；PowerRegisterSuspendResumeNotification
    // 在 DEVICE_NOTIFY_CALLBACK 模式下把 HANDLE 解释为参数结构指针。
    let status = unsafe {
        PowerRegisterSuspendResumeNotification(
            DEVICE_NOTIFY_CALLBACK,
            HANDLE(parameters as *mut _ as *mut core::ffi::c_void),
            &mut handle,
        )
    };
    if status.0 != 0 {
        log::warn!("电源通知注册失败：win32 error {}", status.0);
        return false;
    }
    true
}

#[cfg(not(windows))]
fn register_notifications(_tx: mpsc::Sender<u32>) -> bool {
    false
}

fn current_exe() -> Option<std::path::PathBuf> {
    std::env::current_exe().ok()
}

/// 启动电源守护进程并开始监听休眠通知；只在 GUI 单实例路径调用。
pub fn start_power_guard() {
    let helper_ready = Arc::new(AtomicBool::new(false));
    let helper_pid = Arc::new(AtomicU32::new(0));
    #[cfg(windows)]
    {
        if let Some(exe) = current_exe() {
            let ready_file = std::env::temp_dir().join(format!(
                "cuter-power-ready-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_nanos())
            ));
            let _ = std::fs::remove_file(&ready_file);
            match Command::new(exe)
                .arg("--power-helper")
                .env("CUTER_POWER_PARENT_PID", std::process::id().to_string())
                .env("CUTER_POWER_READY_FILE", &ready_file)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(child) => {
                    let pid = child.id();
                    helper_pid.store(pid, Ordering::Relaxed);
                    let deadline = std::time::Instant::now() + Duration::from_secs(3);
                    let expected = format!("ready {pid}");
                    let mut ready = false;
                    while std::time::Instant::now() < deadline {
                        if std::fs::read_to_string(&ready_file)
                            .is_ok_and(|text| text.trim() == expected)
                        {
                            ready = true;
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(30));
                    }
                    let _ = std::fs::remove_file(&ready_file);
                    helper_ready.store(ready, Ordering::Relaxed);
                    if ready {
                        log::info!("电源守护握手成功：pid={pid} 已注册电源通知");
                    } else {
                        log::warn!(
                            "电源守护握手失败（pid={pid}）；fail-open：休眠前不会退出当前进程，仅保留 panic 兜底"
                        );
                    }
                }
                Err(err) => log::warn!("电源守护进程启动失败：{err}（fail-open）"),
            }
        }
    }
    let ready_for_guard = Arc::clone(&helper_ready);
    let pid_for_guard = Arc::clone(&helper_pid);
    let _ = std::thread::Builder::new()
        .name("cuter-power-guard".to_owned())
        .spawn(move || {
            #[cfg(windows)]
            {
                use windows::Win32::UI::WindowsAndMessaging::{PBT_APMSUSPEND, PBT_APMRESUMEAUTOMATIC};
                let (tx, rx) = mpsc::channel();
                if !register_notifications(tx) {
                    return;
                }
                let test_deadline = test_suspend_ms()
                    .map(|ms| std::time::Instant::now() + Duration::from_millis(ms));
                loop {
                    let kind = if let Some(deadline) = test_deadline {
                        let now = std::time::Instant::now();
                        if now >= deadline {
                            log::warn!("电源自检：模拟收到 PBT_APMSUSPEND");
                            PBT_APMSUSPEND
                        } else {
                            match rx.recv_timeout(deadline - now) {
                                Ok(kind) => kind,
                                Err(_) => continue,
                            }
                        }
                    } else {
                        rx.recv().unwrap_or(0)
                    };
                    if kind == PBT_APMSUSPEND || kind == PBT_APMRESUMEAUTOMATIC {
                        log::warn!(
                            "收到电源事件 kind={kind}（休眠/唤醒）：退出当前 OpenGL 进程，唤醒后由电源守护进程重建"
                        );
                        log::logger().flush();
                        if kind == PBT_APMSUSPEND {
                            let pid = pid_for_guard.load(Ordering::Relaxed);
                            let ready = ready_for_guard.load(Ordering::Relaxed);
                            if !ready || !helper_alive(pid) {
                                log::error!(
                                    "电源守护不可用（ready={ready}, pid={pid}）；fail-open：不退出旧进程，避免唤醒后无人拉起"
                                );
                                log::logger().flush();
                                continue;
                            }
                            // 不能在旧上下文上继续重绘：直接结束旧渲染进程，守护进程在唤醒后拉起新实例。
                            std::process::exit(0);
                        }
                    }
                }
            }
        });
}

/// 轻量守护进程：不创建任何 OpenGL 窗口。父进程正常退出时它也退出；
/// 收到休眠后保留到唤醒，再启动全新的 `--tray` 实例。
pub fn run_power_helper() -> ExitCode {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
            WaitForSingleObject,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
        };

        let parent_pid = std::env::var("CUTER_POWER_PARENT_PID")
            .ok()
            .and_then(|text| text.parse::<u32>().ok());
        let parent = parent_pid.and_then(|pid| {
            // SAFETY: OpenProcess 只查询/等待父进程句柄。
            unsafe {
                OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                    false,
                    pid,
                )
            }
            .ok()
        });
        let (tx, rx) = mpsc::channel();
        if !register_notifications(tx) {
            if let Some(handle) = parent {
                let _ = unsafe { CloseHandle(handle) };
            }
            return ExitCode::from(1);
        }
        // 守护进程长期后台驻留：收紧一次工作集并降低调度优先级，减少常驻内存与 CPU 抢占用。
        let _ = crate::desktop::trim_working_set();
        #[cfg(windows)]
        {
            use windows::Win32::System::Threading::{
                BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass,
            };
            let _ = unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) };
        }
        log::info!("电源守护进程就绪，监视父进程 pid={parent_pid:?}");
        if let Ok(path) = std::env::var("CUTER_POWER_READY_FILE") {
            let _ = std::fs::write(path, format!("ready {}", std::process::id()));
        }
        let mut suspended = false;
        let test_ms = test_suspend_ms();
        let started = std::time::Instant::now();
        loop {
            if let Some(ms) = test_ms {
                let elapsed = started.elapsed();
                if elapsed >= Duration::from_millis(ms / 2) && !suspended {
                    suspended = true;
                    log::info!("电源守护自检：模拟收到休眠通知");
                }
                if elapsed >= Duration::from_millis(ms * 2) {
                    log::info!("电源守护自检：模拟系统唤醒，启动新的 Cuter 托盘实例");
                    break;
                }
            }
            match rx.recv_timeout(if test_ms.is_some() {
                Duration::from_millis(50)
            } else {
                Duration::from_millis(2000)
            }) {
                Ok(PBT_APMSUSPEND) => {
                    suspended = true;
                    log::info!("电源守护：收到休眠通知，等待系统唤醒");
                }
                Ok(PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) => {
                    if suspended {
                        log::info!("电源守护：系统已唤醒，启动全新的 Cuter 托盘实例");
                        break;
                    }
                }
                Ok(kind) => log::debug!("电源守护：忽略电源事件 {kind}"),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
            if !suspended
                && let Some(handle) = parent
                && unsafe { WaitForSingleObject(handle, 0) }.0 == 0
            {
                log::info!("电源守护：父进程已正常退出，守护进程随之退出");
                let _ = unsafe { CloseHandle(handle) };
                return ExitCode::SUCCESS;
            }
        }
        if let Some(handle) = parent {
            // 给旧进程一点退出时间，释放单实例互斥量。
            let _ = unsafe { WaitForSingleObject(handle, 2000) };
            let _ = unsafe { CloseHandle(handle) };
        }
        if let Some(exe) = current_exe() {
            match Command::new(exe)
                .arg("--tray")
                .env("CUTER_POWER_RESTARTED", "1")
                .env_remove("CUTER_TEST_POWER_SUSPEND_AFTER_MS")
                .spawn()
            {
                Ok(child) => log::info!("电源守护：已拉起新实例 pid={}", child.id()),
                Err(err) => log::error!("电源守护：唤醒后启动失败：{err}"),
            }
        }
        ExitCode::SUCCESS
    }
    #[cfg(not(windows))]
    {
        ExitCode::SUCCESS
    }
}
