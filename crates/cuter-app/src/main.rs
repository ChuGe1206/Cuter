//! Cuter 命令行入口。
//!
//! 除了托盘常驻模式，还提供一组**无界面**子命令：
//!
//! ```text
//! cuter                          启动托盘 + 设置窗口
//! cuter --capture                启动并立刻进入框选
//! cuter --full [--out a.png]     直接截取整个虚拟桌面
//! cuter --monitor [--out a.png]  截取鼠标所在显示器
//! cuter --region 100,100,800,600 截取指定区域
//! cuter --list-monitors          打印显示器信息
//! cuter --copy                   把结果放进剪贴板
//! ```
//!
//! 无界面子命令不只是「顺带的功能」：它是**唯一能在没有交互桌面的环境里验证捕获
//! 链路是否正确**的手段，因此所有捕获相关的能力都从这里暴露一份。

#![warn(missing_docs)]

mod app;
mod desktop;
mod icon;
mod logging;
mod overlay_host;
mod power;
mod save_dialog;
mod single_instance;

#[macro_use]
extern crate cuter_ui;

use cuter_ui::tr;
use std::process::ExitCode;

use cuter_core::capture::desktop_capture;
use cuter_core::config::Config;
use cuter_core::frame::Frame;
use cuter_core::geom::Rect;

use crate::app::{CaptureRequest, CuterApp, LaunchOptions};
use crate::single_instance::{Acquire, Activation, Guard};

/// 解析后的命令行参数。
#[derive(Debug, Default)]
struct Cli {
    help: bool,
    version: bool,
    capture: bool,
    /// 启动后只驻留托盘（开机自启用的就是它：不能让开机蹦出一个设置窗口）。
    tray: bool,
    full: bool,
    monitor: bool,
    list_monitors: bool,
    region: Option<String>,
    out: Option<String>,
    copy: bool,
    pin: bool,
    /// 启动后打开截图历史面板（`cuter --history`）。
    history: bool,
    /// 启动后打开自绘的托盘菜单面板（`cuter --tray-menu`）。
    ///
    /// 这个菜单平时只能右键托盘图标打开，而托盘图标在通知区域、合成点击很不可靠。
    /// 这条入口让探针能直接核对它的版面，自己也不用去点通知区域。
    tray_menu: bool,
    /// 启动后直接打开「设置 → 关于」页（`cuter --about`）。
    ///
    /// 和 `--tray-menu` 同一个理由：更新检查那一栏就在这一页，而"先打开设置、再点左边
    /// 导航里的第十二项"这种合成点击不可靠；有了它，探针能确定性地核对这一页的版面。
    about: bool,
    /// 转交给已在跑的实例：隐藏 / 显示当前组的贴图（`cuter --toggle-pins`）。
    ///
    /// 与 `--capture` 同一条路（单实例转交），所以可以绑到别的工具的快捷键上，
    /// 也**不依赖键盘注入**——探针就是靠它做确定性验证的。
    toggle_pins: bool,
    /// 转交给已在跑的实例：切到下一个贴图分组（`cuter --next-pin-group`）。
    next_pin_group: bool,
    /// 转交给已在跑的实例：取消所有贴图的鼠标穿透（`cuter --clear-pin-click-through`）。
    ///
    /// 和托盘菜单里那一项走的是**同一个处理函数**。开穿透的贴图收不到任何鼠标消息，
    /// 自己既不能右键也不能拖，只能靠窗口外的出口把它救回来；除了托盘菜单，这条命令行
    /// 出口让"救回来"这件事可以被脚本/探针确定性地验证。
    clear_pin_click_through: bool,
    /// 隐藏的自检开关：故意 panic，用来验证"崩溃现场落盘 + panic hook"这条链路。
    self_test_panic: bool,
    /// 隐藏的内部子命令：电源守护进程（休眠前旧进程退出，唤醒后由它拉起新实例）。
    power_helper: bool,
    /// 无界面地打开/关闭开机自启（安装器与卸载器调用的就是它）。
    ///
    /// 为什么不直接写注册表就完事：自启是"配置 + 注册表"两处状态，必须由**同一个作用点**
    /// （`desktop::reconcile_autostart`）来写；否则装完第一次启动，启动时的对账就会
    /// 按配置里的旧值把它改回去。
    set_autostart: Option<bool>,
}

impl Cli {
    /// 是否走无界面路径。
    fn headless(&self) -> bool {
        self.full || self.monitor || self.region.is_some() || self.list_monitors
    }

    /// 转交给已在运行实例的请求；普通启动则把已有实例叫到前台。
    fn activation(&self) -> Activation {
        if self.capture {
            Activation::Capture
        } else if self.pin {
            Activation::Pin
        } else if self.history {
            Activation::History
        } else if self.tray_menu {
            Activation::TrayMenu
        } else if self.about {
            Activation::About
        } else if self.toggle_pins {
            Activation::TogglePins
        } else if self.next_pin_group {
            Activation::NextPinGroup
        } else if self.clear_pin_click_through {
            Activation::ClearPinClickThrough
        } else {
            Activation::Show
        }
    }

    /// 校验参数组合；错误消息即用户看到的用法提示。
    fn validate(&self) -> Result<(), String> {
        let modes = [self.full, self.monitor, self.region.is_some(), self.capture]
            .into_iter()
            .filter(|chosen| *chosen)
            .count();
        if modes > 1 {
            return Err("--full / --monitor / --region / --capture 只能选一个".to_owned());
        }

        // `--out` 和 `--copy` 只由无界面捕获路径消费；单独给出或跟 `--capture` 同用时，
        // GUI 路径会静默忽略它们（甚至常驻不退出），所以必须在参数阶段拒绝。
        let captures_headless = self.full || self.monitor || self.region.is_some();
        if (self.copy || self.out.is_some()) && !captures_headless {
            return Err("--out / --copy 只能和 --full、--monitor 或 --region 一起使用".to_owned());
        }
        if self.list_monitors && (self.capture || captures_headless) {
            return Err("--list-monitors 不能和截图模式同时使用".to_owned());
        }

        // 这些开关只由 GUI（或已运行 GUI 的 IPC）消费。无界面命令不会读取它们，
        // 与其静默忽略，不如把写错的脚本直接挡在入口。
        let gui_only = [
            ("--tray", self.tray),
            ("--pin / -p", self.pin),
            ("--history", self.history),
            ("--tray-menu", self.tray_menu),
            ("--about", self.about),
            ("--toggle-pins", self.toggle_pins),
            ("--next-pin-group", self.next_pin_group),
            ("--clear-pin-click-through", self.clear_pin_click_through),
        ];
        let gui_only: Vec<&str> = gui_only
            .into_iter()
            .filter_map(|(name, chosen)| chosen.then_some(name))
            .collect();
        if self.headless() && !gui_only.is_empty() {
            return Err(format!(
                "无界面模式下不能使用仅 GUI 的开关：{}",
                gui_only.join(" / ")
            ));
        }
        Ok(())
    }
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Cli, String> {
    let mut cli = Cli::default();
    let mut args = args.peekable();

    while let Some(arg) = args.next() {
        apply_flag(&mut cli, &arg, &mut args)?;
    }

    cli.validate()?;
    Ok(cli)
}

/// 把单个参数写入 `Cli`；需要值的选项从 `args` 取下一个。
fn apply_flag(
    cli: &mut Cli,
    arg: &str,
    args: &mut impl Iterator<Item = String>,
) -> Result<(), String> {
    match arg {
        "-h" | "--help" => cli.help = true,
        "-V" | "--version" => cli.version = true,
        "-c" | "--capture" => cli.capture = true,
        "--tray" => cli.tray = true,
        "--full" | "--desktop" => cli.full = true,
        "-m" | "--monitor" => cli.monitor = true,
        "--list-monitors" => cli.list_monitors = true,
        "--copy" => cli.copy = true,
        "-p" | "--pin" => cli.pin = true,
        "--history" => cli.history = true,
        "--tray-menu" => cli.tray_menu = true,
        "--about" => cli.about = true,
        "--toggle-pins" => cli.toggle_pins = true,
        "--next-pin-group" => cli.next_pin_group = true,
        "--clear-pin-click-through" => cli.clear_pin_click_through = true,
        // 安装器/卸载器用：无界面地改开机自启（写配置 + 注册表），然后自己退出。
        "--enable-autostart" => cli.set_autostart = Some(true),
        "--disable-autostart" => cli.set_autostart = Some(false),
        // 只给开发者/CI 用：验证 panic 也会留下现场。不出现在 --help 里。
        "--self-test-panic" => cli.self_test_panic = true,
        "--power-helper" => cli.power_helper = true,
        "-o" | "--out" => {
            cli.out = Some(
                args.next()
                    .ok_or_else(|| fill!(tr!("{} 缺少参数：需要给出输出文件路径"), arg))?,
            );
        }
        "-r" | "--region" => {
            cli.region = Some(
                args.next()
                    .ok_or_else(|| fill!(tr!("{} 缺少参数：需要 x,y,w,h"), arg))?,
            );
        }
        other if other.starts_with("--out=") => {
            cli.out = Some(other["--out=".len()..].to_owned());
        }
        other if other.starts_with("--region=") => {
            cli.region = Some(other["--region=".len()..].to_owned());
        }
        other => return Err(fill!(tr!("未知参数：{}（用 --help 查看用法）"), other)),
    }
    Ok(())
}

/// `--help` 帮助文本模板；`{version}` 与 `{config_path}` 在输出前替换。
const HELP_TEMPLATE: &str = "Cuter {version} —— 纯 Rust 的截图 / 标注 / 贴图工具

用法：
  cuter [选项]

启动方式：
  -c, --capture            启动后立即进入框选截图
      --tray               启动后只驻留托盘，不显示窗口（开机自启用的就是它）
      --full               截取整个虚拟桌面（无界面）
  -m, --monitor            截取鼠标所在显示器（无界面）
  -r, --region x,y,w,h     截取指定区域（无界面，物理像素）
      --list-monitors      打印显示器列表后退出

输出：
  -o, --out <路径>         保存到指定文件（扩展名决定格式：png/jpg/webp/bmp）
      --copy               把结果复制到系统剪贴板

贴图：
  -p, --pin                启动后把剪贴板里的图片贴到鼠标位置

历史：
      --history            打开截图历史面板（最近几张，可再复制 / 再贴图）

托盘菜单：
      --tray-menu          直接打开托盘右键菜单（平时要右键通知区域里的托盘图标）

设置窗口：
      --about              直接打开「设置 → 关于」页（更新检查就在这一页）

贴图组（转交给已在跑的实例，可绑到别的工具的快捷键上）：
      --toggle-pins        隐藏 / 显示当前组的贴图（同一组内的贴图一起动）
      --clear-pin-click-through
                           取消所有贴图的鼠标穿透（开了穿透的贴图收不到鼠标消息，
                           这是托盘菜单之外的第二个出口，方便脚本救回来）
      --next-pin-group     切到下一个贴图分组

其它：
  -h, --help               显示本帮助
  -V, --version            显示版本
      --enable-autostart   无界面地打开开机自启（安装器用；改配置与注册表后退出）
      --disable-autostart  无界面地关闭开机自启（卸载器用）

示例：
  cuter --full --out shot.png
  cuter --region 0,0,1920,1080 --copy
  cuter --capture
  cuter --pin              （先把图片复制到剪贴板）

配置文件：{config_path}
";

fn print_help() {
    let help = HELP_TEMPLATE
        .replace("{version}", cuter_core::VERSION)
        .replace("{config_path}", &Config::path().display().to_string());
    println!("{help}");
}

/// 解析 `x,y,w,h`。
fn parse_region(text: &str) -> Result<Rect, String> {
    let parts: Vec<&str> = text.split([',', 'x', 'X']).collect();
    if parts.len() != 4 {
        return Err(fill!(tr!("区域格式应为 x,y,w,h，实际为「{}」"), text));
    }
    let mut values = [0i32; 4];
    for (index, part) in parts.iter().enumerate() {
        values[index] = part
            .trim()
            .parse::<i32>()
            .map_err(|_| fill!(tr!("区域里的「{}」不是整数"), part))?;
    }
    let (x, y, w, h) = (values[0], values[1], values[2], values[3]);
    if w <= 0 || h <= 0 {
        return Err(fill!(tr!("区域的宽高必须为正数，实际为 {}×{}"), w, h));
    }
    Ok(Rect::new(x, y, w as u32, h as u32))
}

/// 这个标准句柄是否真的连在当前控制台上（而不是文件/管道/无效句柄）。
#[cfg(windows)]
fn is_console_stdio_handle(handle: windows::Win32::Foundation::HANDLE) -> bool {
    use windows::Win32::System::Console::{CONSOLE_MODE, GetConsoleMode};
    if handle.is_invalid() || handle.0.is_null() {
        return false;
    }
    let mut mode = CONSOLE_MODE::default();
    // SAFETY: `handle` 是刚查询到的标准句柄；`mode` 是本栈上的可写值。
    unsafe { GetConsoleMode(handle, &mut mode).is_ok() }
}

/// 给即将失效的标准槽准备一个有效的空设备：写入丢弃、读取立即 EOF。
/// 用 std 的 `File` 打开 `NUL`，不额外引入 Win32 文件 API feature。
#[cfg(windows)]
fn open_nul_stdio_file() -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open("NUL")
}

/// 把「只属于我们自己的」控制台窗口丢掉。
///
/// 程序刻意保持**控制台子系统**，因为 `cuter.exe --full --out x.png` 这类无界面
/// 用法必须满足三件事：cmd / PowerShell **会等它跑完**、stdout 能被重定向、退出码
/// 能传出去（`tools/probe/*.ps1` 整条链路都依赖这些）。GUI 子系统做不到前两条。
///
/// 代价是：双击（或 `Start-Process`、计划任务）启动时，Windows 会**先**给进程建一个
/// 独立的控制台窗口再让它开始跑 —— 用户看到的是一个黑框一闪，像没做完的命令行工具。
///
/// 判据是 `GetConsoleProcessList` 返回的**共享该控制台的进程数**：
///
/// * `== 1`：这个控制台是专门给我们开的（双击 / 新进程组），立刻 `FreeConsole` 丢掉；
/// * `>= 2`：它是 cmd / PowerShell 的控制台，**必须保留**，否则 CLI 输出会消失。
///
/// `FreeConsole` 会关闭由它分配的控制台标准句柄，却不会清掉进程标准槽里的旧数值。
/// 因此释放前要逐个判断 stdin/stdout/stderr 是否控制台句柄；释放后只替换这些槽为
/// 进程生命期持有的 `NUL` 句柄。重定向到文件/管道的槽保持原样，输出不丢；已被释放
/// 的控制台槽不再悬垂到可能被 `CreateFile` 复用的数值上，`println!` 写 `NUL` 成功，
/// 也不会 panic 或写进 `cuter.log`。
///
/// 返回 0 或无法准备安全回退时什么都不做：宁可留一个控制台窗口，也不能把输出弄丢。
#[cfg(windows)]
fn detach_orphan_console() {
    use windows::Win32::System::Console::{
        FreeConsole, GetConsoleProcessList, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };

    let mut owners = [0u32; 4];
    // SAFETY: `owners` 是长度为 4 的可写数组，函数最多写入 4 个元素并返回
    // 「共享此控制台的进程总数」；进程数超过 4 时返回值大于 4，我们据此走保留分支。
    let count = unsafe { GetConsoleProcessList(&mut owners) };
    if count != 1 {
        return;
    }

    let slots = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE];
    // 在释放控制台之前先准备好替代句柄。任何一个打不开就放弃 detach，保持原状：
    // 绝不先关控制台、再留下无法写入的 stdout/stderr。
    let Some(nul_files) = prepare_nul_stdio(&slots) else {
        return;
    };

    // SAFETY: 无参数、无前置条件；失败时仍连着原控制台，已打开的 NUL 文件随局部变量关闭。
    if unsafe { FreeConsole() }.is_err() {
        return;
    }

    install_nul_stdio(&slots, nul_files);
}

/// 在释放控制台之前，为每个连在控制台上的标准槽准备一个 NUL 文件。
///
/// 任何一个打不开就返回 `None`：宁可留一个控制台窗口，也不能把输出弄丢。
#[cfg(windows)]
fn prepare_nul_stdio(
    slots: &[windows::Win32::System::Console::STD_HANDLE; 3],
) -> Option<[Option<std::fs::File>; 3]> {
    use windows::Win32::System::Console::GetStdHandle;

    let mut nul_files: [Option<std::fs::File>; 3] = std::array::from_fn(|_| None);
    for (index, slot) in slots.iter().enumerate() {
        // 必须在 FreeConsole 之前分类：之后原来属于控制台的句柄已经失效。
        // SAFETY: 只查询指定标准槽的句柄，不转移所有权。
        let handle = match unsafe { GetStdHandle(*slot) } {
            Ok(handle) => handle,
            Err(_) => continue,
        };
        if !is_console_stdio_handle(handle) {
            continue;
        }
        let Ok(file) = open_nul_stdio_file() else {
            return None;
        };
        nul_files[index] = Some(file);
    }
    Some(nul_files)
}

/// 释放控制台后，把原来由控制台占用的标准槽换成进程生命期持有的 NUL 句柄。
#[cfg(windows)]
fn install_nul_stdio(
    slots: &[windows::Win32::System::Console::STD_HANDLE; 3],
    nul_files: [Option<std::fs::File>; 3],
) {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Console::SetStdHandle;

    for (slot, file) in slots.iter().zip(nul_files) {
        let Some(file) = file else {
            // 原本就是重定向的文件/管道：句柄未被 FreeConsole 关闭，保留不碰。
            continue;
        };
        let raw = file.as_raw_handle();
        let handle = HANDLE(raw);
        // SAFETY: `file` 是有效的 NUL 设备句柄；SetStdHandle 只记录该数值。
        if unsafe { SetStdHandle(*slot, handle) }.is_ok() {
            // 标准槽保存的是裸数值，文件对象必须活到进程结束，否则又变回悬垂句柄。
            std::mem::forget(file);
        } else {
            // 极端失败下也不要保留旧的已关闭数值，免得之后被复用后发生串写。
            // SAFETY: 与上面相同，仅写标准槽。
            // 写入默认句柄失败时没有更安全的回退，只能让该槽保持不可写。
            let _ = unsafe { SetStdHandle(*slot, HANDLE::default()) };
            // `file` 在此析构并关闭；该槽最多退化为不可写，而不是写进无关文件。
        }
    }
}

#[cfg(not(windows))]
fn detach_orphan_console() {}

#[cfg(windows)]
fn setup_dpi_awareness() {
    cuter_core::capture::ensure_dpi_awareness();
}

#[cfg(not(windows))]
fn setup_dpi_awareness() {}

/// 把控制台输入输出切到 UTF-8。
///
/// Windows 控制台默认代码页是 GBK(936)，而 Rust 写出去的日志与 `println!` 都是
/// UTF-8 字节，于是所有中文都会变成「鎸夊叧閿瓧」这样的乱码。这个坑只有在真正
/// 往控制台打印中文时才会暴露（重定向到文件时反而是对的），所以必须显式切换。
#[cfg(windows)]
fn setup_console_utf8() {
    use windows::Win32::System::Console::{SetConsoleCP, SetConsoleOutputCP};
    const CP_UTF8: u32 = 65001;
    // SAFETY: 两个调用只接受一个 u32 代码页编号，失败时返回错误，不影响内存安全。
    // 设置失败只影响中文控制台显示，不阻断 CLI，因此显式忽略。
    unsafe {
        let _ = SetConsoleOutputCP(CP_UTF8);
        let _ = SetConsoleCP(CP_UTF8);
    }
}

#[cfg(not(windows))]
fn setup_console_utf8() {}

fn init_logging() {
    // 控制台 + 落盘（`%APPDATA%\Cuter\logs\cuter.log`，按大小滚动），见 `logging` 模块。
    // 文档（HANDOFF 6.6）里让用户用 `CUTER_LOG=debug`，两个变量都认（在 `logging::init` 里）。
    logging::init();
    // panic 也要有据可查：写日志 + （GUI 模式下）弹一个说明框。
    logging::install_panic_hook();
}

/// 无界面路径上的捕获后端：**跟随 `capture.backend` 配置**，拿不到就回退 GDI。
///
/// 与 GUI 的差别：无界面是"一次性的"，没有后台预热的机会，所以这里直接建。
/// DXGI 建一次要上秒（实测 1.76 s），因此无界面路径**默认仍然用 GDI**
/// （配置里写 dxgi 才会付出这个代价）——脚本化截图通常更在意"别卡半天"。
fn headless_backend() -> Result<Box<dyn cuter_core::capture::ScreenCapture>, String> {
    let config = Config::load();
    if config.capture.backend == cuter_core::capture::CaptureBackend::Gdi {
        return desktop_capture().map_err(|e| fill!(tr!("捕获后端不可用：{}"), e));
    }
    let start = std::time::Instant::now();
    match cuter_core::capture::desktop_capture_with(config.capture.backend) {
        Ok(backend) => {
            log::info!(
                "无界面捕获使用 {}（建立耗时 {} ms）",
                backend.backend_name(),
                start.elapsed().as_millis()
            );
            Ok(backend)
        }
        Err(err) => {
            log::warn!(
                "{} 后端不可用（{err}），回退 GDI",
                config.capture.backend.label()
            );
            desktop_capture().map_err(|e| fill!(tr!("捕获后端不可用：{}"), e))
        }
    }
}

fn print_monitors() -> Result<(), String> {
    let backend = desktop_capture().map_err(|e| fill!(tr!("捕获后端不可用：{}"), e))?;
    println!("捕获后端：{}", backend.backend_name());
    let monitors = backend
        .monitors()
        .map_err(|e| fill!(tr!("枚举显示器失败：{}"), e))?;
    for monitor in &monitors {
        println!(
            "  {} 位置=({},{}) 物理={}×{} 逻辑={:.0}×{:.0} 缩放={:.0}%{}",
            monitor.name,
            monitor.bounds.x,
            monitor.bounds.y,
            monitor.bounds.w,
            monitor.bounds.h,
            monitor.logical_size().0,
            monitor.logical_size().1,
            monitor.scale_factor * 100.0,
            if monitor.is_primary { "  [主屏]" } else { "" }
        );
    }
    Ok(())
}

/// 无界面自动保存的第 `index` 个候选路径：0 是原名，之后沿用 GUI 的 `_1`、`_2`
/// 后缀并把序号放在扩展名之前（`shot_1.png`，不变成 `shot.png_1`）。
fn next_unique_path(dir: &std::path::Path, name: &str, index: u64) -> std::path::PathBuf {
    if index == 0 {
        return dir.join(name);
    }
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() => {
            dir.join(format!("{stem}_{index}.{extension}"))
        }
        _ => dir.join(format!("{name}_{index}")),
    }
}

/// 用 `create_new` 原子占住一个当前不存在的输出路径，避免并发无界面截图在同一秒
/// 选中同一个默认文件名后互相截断。返回的占位文件必须保留到保存开始/结束，由调用方
/// 负责在保存失败时删除占位。
fn reserve_unique_path(
    dir: &std::path::Path,
    name: &str,
) -> std::io::Result<(std::path::PathBuf, std::fs::File)> {
    let mut index = 0u64;
    loop {
        let candidate = next_unique_path(dir, name, index);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => return Ok((candidate, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                index = index.checked_add(1).ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        "同名输出文件过多，无法再生成序号",
                    )
                })?;
            }
            Err(err) => return Err(err),
        }
    }
}

/// 无界面捕获。
fn run_headless(cli: &Cli) -> Result<(), String> {
    if cli.list_monitors {
        return print_monitors();
    }

    let backend = headless_backend()?;
    let frame = capture_headless_frame(cli, backend.as_ref())?;
    println!("捕获成功：{} × {} 像素", frame.size().w, frame.size().h);

    if cli.copy {
        desktop::copy_image(&frame)?;
        println!("已复制到剪贴板");
    }

    let config = Config::load();
    let (path, placeholder) = reserve_headless_output(cli, &config, &frame)?;
    // 与界面里的保存共用同一条规则：**扩展名优先，质量来自配置**。
    // 直接用 `Frame::save` 会从扩展名反推一个内置质量，把 `save.quality` 吃掉。
    let format = cuter_core::frame::ImageFormat::from_path(&path)
        .unwrap_or_else(|| config.save.image_format())
        .with_quality(config.save.quality);
    if let Err(err) = frame.save_as(&path, format) {
        let message = fill!(tr!("保存失败：{}"), err);
        cleanup_placeholder(placeholder.as_deref());
        return Err(message);
    }
    println!("已保存：{}", path.display());
    Ok(())
}

/// 按命令行选择的区域/显示器/整桌面抓一帧。
fn capture_headless_frame(
    cli: &Cli,
    backend: &dyn cuter_core::capture::ScreenCapture,
) -> Result<Frame, String> {
    let frame = if let Some(region) = &cli.region {
        let region = parse_region(region)?;
        backend
            .capture_region(region)
            .map_err(|e| fill!(tr!("捕获区域失败：{}"), e))?
    } else if cli.monitor {
        let shot = backend
            .capture_desktop()
            .map_err(|e| fill!(tr!("捕获屏幕失败：{}"), e))?;
        let cursor = shot.cursor.unwrap_or(shot.bounds.origin());
        let monitor = shot
            .monitor_at(cursor)
            .ok_or_else(|| "找不到鼠标所在的显示器".to_owned())?
            .clone();
        shot.crop_global(monitor.bounds)
    } else {
        backend
            .capture_desktop()
            .map_err(|e| fill!(tr!("捕获屏幕失败：{}"), e))?
            .frame
    };
    Ok(frame)
}

/// 解析输出路径；未指定 `--out` 时在保存目录里原子预占一个唯一名字。
fn reserve_headless_output(
    cli: &Cli,
    config: &Config,
    frame: &Frame,
) -> Result<(std::path::PathBuf, Option<std::path::PathBuf>), String> {
    let Some(path) = &cli.out else {
        let dir = config.save.resolved_dir();
        std::fs::create_dir_all(&dir).map_err(|e| fill!(tr!("创建目录失败：{}"), e))?;
        // 无界面路径没有"前台程序"这个概念，用最小上下文（`{app}` 会是空串）。
        let stem = cuter_core::config::render_filename(
            &config.save.filename_pattern,
            &cuter_core::config::NameContext::minimal(
                cuter_core::config::LocalTime::now(),
                frame.size(),
            ),
        );
        let name = format!("{stem}.{}", config.save.image_format().extension());
        let (path, placeholder) =
            reserve_unique_path(&dir, &name).map_err(|e| fill!(tr!("预留输出文件失败：{}"), e))?;
        // 路径已由 create_new 原子占住；关闭占位句柄，随后 save_as 写入同一路径。
        drop(placeholder);
        let placeholder_path = path.clone();
        return Ok((path, Some(placeholder_path)));
    };
    Ok((std::path::PathBuf::from(path), None))
}

/// 保存失败时清理未完成的输出占位；清理失败只记日志，不覆盖原始错误。
fn cleanup_placeholder(placeholder: Option<&std::path::Path>) {
    let Some(placeholder) = placeholder else {
        return;
    };
    if let Err(remove_err) = std::fs::remove_file(placeholder) {
        log::warn!(
            "清理未完成的输出占位失败（{}）：{remove_err}",
            placeholder.display()
        );
    }
}

fn run_gui(cli: Cli) -> ExitCode {
    let config = Config::load();

    // GUI 路径下 panic 除了写日志，还要给用户一个能看懂的提示框
    // （托盘程序 panic 之后是"闪一下消失"，用户完全不知道发生了什么）。
    logging::enable_panic_dialog();

    let instance = match acquire_instance(&cli) {
        Ok(instance) => instance,
        Err(code) => return code,
    };
    clear_click_through_for_first_instance(&cli, &instance);

    log::info!(
        "启动时间线[单实例守卫就绪]：+{} ms",
        desktop::since_process_start_ms()
    );

    let options = build_native_options(&cli, &config);
    let launch = build_launch_options(&cli, &config, instance);

    // 休眠/唤醒保护：提前启动轻量守护进程；收到 PBT_APMSUSPEND 时由电源线程退出旧 GL 进程，
    // 唤醒后守护进程启动全新的 --tray 实例，避免旧 WGL 上下文失效后 make_current panic。
    power::start_power_guard();

    log::info!(
        "启动时间线[交给 eframe（含窗口与 GL 上下文）]: +{} ms",
        desktop::since_process_start_ms()
    );
    let result = eframe::run_native(
        "Cuter",
        options,
        Box::new(move |cc| Ok(Box::new(CuterApp::new_with(cc, launch)?))),
    );

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("界面启动失败：{err}");
            ExitCode::FAILURE
        }
    }
}

/// 拿到单实例守卫；若已有实例在跑，则把这次启动转交过去并返回退出码。
fn acquire_instance(cli: &Cli) -> Result<Option<Guard>, ExitCode> {
    // 单实例守卫必须在**创建窗口之前**拿到：全局热键是进程独占的，
    // 第二个实例注册不上它，用户看到的是「按了热键没反应」。
    // 无界面子命令不走这里（它们本来就允许并行），所以守卫只覆盖 GUI 路径。
    match Guard::acquire() {
        Acquire::First(guard) => Ok(Some(guard)),
        Acquire::AlreadyRunning => {
            // 把「用户又启动了一次」这件事转交给已经在跑的实例，然后自己退出。
            // `--tray` 的语义就是“只驻留，不显示窗口”。已有一个实例在托盘里时已经满足，
            // 既不能转发 `Show` 把设置窗口弹出来，也没有必要再发别的激活请求。
            if cli.tray {
                // 自动重启（电源守护/panic 恢复）时旧进程可能还没来得及释放单实例互斥体。
                // 不能像普通重复启动那样立刻成功退出，否则重启者和旧进程都没了→零实例。
                let restarting = std::env::var_os("CUTER_POWER_RESTARTED").is_some()
                    || std::env::var_os("CUTER_PANIC_RESTARTED").is_some();
                if restarting {
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                    while std::time::Instant::now() < deadline {
                        std::thread::sleep(std::time::Duration::from_millis(100));
                        match Guard::acquire() {
                            Acquire::First(guard) => {
                                log::info!("自动重启：旧实例互斥体已释放，新实例接管");
                                return Ok(Some(guard));
                            }
                            Acquire::AlreadyRunning => {}
                            Acquire::Unavailable(err) => {
                                log::warn!("自动重启等待期间单实例守卫不可用（{err}）");
                                return Ok(None);
                            }
                        }
                    }
                    eprintln!("Cuter 自动重启超时：旧实例仍未释放单实例守卫，请稍后重试。");
                    return Err(ExitCode::FAILURE);
                }
                println!("Cuter 已经在运行（托盘里），无需重复启动。");
                return Err(ExitCode::SUCCESS);
            }
            if Guard::forward(cli.activation()) {
                println!("Cuter 已经在运行（托盘里），已把这次启动转交给它。");
                return Err(ExitCode::SUCCESS);
            }
            // 转交失败只有一种常见原因：那个实例正在退出。如实报告，不假装成功。
            eprintln!("Cuter 已经在运行，但没能把这次启动转交给它，请稍后再试。");
            Err(ExitCode::FAILURE)
        }
        Acquire::Unavailable(err) => {
            // 宁可多开一个实例，也不能因为创建不了内核对象就不让用户用
            log::warn!("单实例守卫不可用（{err}），本次启动没有重复实例保护");
            Ok(None)
        }
    }
}

/// `--clear-pin-click-through` 的“本进程就是活着的那个实例”分支：
/// 没有活着的贴图要救，但配置里那一格必须清掉——否则下次贴图一打开又是
/// “收不到任何鼠标消息”的状态（那条出口就失去意义了）。
fn clear_click_through_for_first_instance(cli: &Cli, instance: &Option<Guard>) {
    if instance.is_none() || !cli.clear_pin_click_through {
        return;
    }
    let mut cfg = Config::load();
    if cfg.pin.click_through {
        cfg.pin.click_through = false;
        if let Err(err) = cfg.save() {
            log::warn!("取消贴图鼠标穿透时保存配置失败：{err}");
        }
    }
}

/// 组装 eframe 原生窗口选项。
fn build_native_options(cli: &Cli, config: &Config) -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Cuter")
            .with_app_id("cuter")
            // 自绘标题栏替掉系统装饰：系统那条白条和深色界面完全是两套东西（用户截图指出）。
            // 代价是窗口自己也失去了系统缩放边框，所以在 `app.rs` 里用
            // `ViewportCommand::BeginResize` 接管了八向缩放。
            .with_decorations(false)
            // 设置窗口不需要最大化/全屏：布局按 780×596 的桌面窗口设计。
            .with_maximize_button(false)
            // eframe/glow 的 GL 配置只按 ROOT viewport 的 transparent 决定是否申请 alpha；
            // 根窗口必须同样开启透明，子视口（贴图）的真实透明度才会被 DWM 合成。
            // 设置/遮罩/托盘根界面仍自绘完整背景，不依赖透明清屏显示桌面。
            .with_transparent(true)
            // 高度多给 36px，客户区高度与加标题栏之前保持一致
            .with_inner_size([780.0, 596.0])
            // 根窗口同时被托盘菜单临时借用（紧凑面板约 248×306）；设置页自己的
            // 560×416 下限在 app::logic 里按窗口模式动态强制，不能把托盘顶到更大。
            .with_min_inner_size([240.0, 300.0])
            .with_icon(icon::window_icon())
            .with_visible(
                !config.general.start_in_tray
                    && !cli.capture
                    && !cli.tray
                    && !cli.history
                    && !cli.tray_menu
                    && !cli.about,
            ),
        renderer: eframe::Renderer::Glow,
        // 试过 `vsync: false`（想压"按下热键到看见遮罩"的延迟），但 eframe 0.36 的
        // `NativeOptions` 已经没有这个字段了；实测 eframe→第一帧 稳定在 ~140 ms，
        // 那一段是 winit + GL 上下文创建，不是交换缓冲的等待（见 HANDOFF 第 34 节）。
        ..Default::default()
    }
}

/// 组装交给 `CuterApp` 的启动选项（含单实例守卫与首屏动作）。
fn build_launch_options(cli: &Cli, config: &Config, instance: Option<Guard>) -> LaunchOptions {
    // 守卫随 `LaunchOptions` 进入 `CuterApp`，因此**活得和窗口一样久**；
    // 进程退出时随 app 一起析构，互斥体自动释放。
    LaunchOptions {
        start_request: cli.capture.then_some(CaptureRequest::Region),
        start_pin: cli.pin,
        start_history: cli.history,
        start_tray_menu: cli.tray_menu,
        start_about: cli.about,
        // 托盘驻留模式、`--capture` 直接进框选、`--tray`、`--history`、`--tray-menu`：
        // 主窗口都不该出现在桌面上
        start_hidden: config.general.start_in_tray
            || cli.capture
            || cli.tray
            || cli.history
            || cli.tray_menu
            || cli.about,
        instance,
    }
}

/// 无界面地打开/关闭开机自启（安装器与卸载器调用）。
///
/// 顺序很重要：**先写配置、再写注册表**。如果反过来，中途失败会留下
/// "注册表开着、配置关着"的状态，而下一次启动的对账会把它改回配置说的那个值——
/// 用户会觉得"装了但自启没生效"。
///
/// 两处状态都要**核对一遍**再返回成功：安装器拿到的退出码就是安装成功与否的依据，
/// 悄悄只改一半是最糟的结果。
fn apply_autostart(request: desktop::AutostartRequest) -> Result<(), String> {
    let enabled = request == desktop::AutostartRequest::Enable;
    let mut config = Config::load();
    let previous = config.general.autostart;
    config.general.autostart = enabled;
    config.sanitize();
    config
        .save()
        .map_err(|e| fill!(tr!("保存配置失败：{}"), e))?;

    // 先让 desktop 做完整的写入 + 回读校验（错误不再被吞掉），这里再做一次独立核对。
    // 任何一步失败都要把刚写入的配置恢复，避免留下“配置开、注册表关”的半状态。
    let verified = verify_autostart(request);

    match verified {
        Ok(command) => {
            if enabled {
                println!("开机自启已打开：{command}");
            } else {
                println!("开机自启已关闭");
            }
            Ok(())
        }
        Err(err) => {
            config.general.autostart = previous;
            match config.save() {
                Ok(()) => Err(err),
                Err(rollback) => Err(format!("{err}；同时恢复原自启配置失败：{}", rollback)),
            }
        }
    }
}

/// 写完配置与注册表后做一次独立的回读核对；成功时返回当前自启命令（关闭时为空串）。
fn verify_autostart(request: desktop::AutostartRequest) -> Result<String, String> {
    desktop::reconcile_autostart_checked(request)?;
    let exe = std::env::current_exe().map_err(|e| fill!(tr!("取不到自身路径：{}"), e))?;
    match request {
        desktop::AutostartRequest::Enable => {
            let want = desktop::autostart_command(&exe);
            match desktop::autostart_entry() {
                Some(command) if command == want => Ok(command),
                Some(command) => Err(fill!(
                    tr!("配置已写入，但注册表里的自启项没有指向当前程序：{}"),
                    command
                )),
                None => Err("配置已写入，但注册表里没有出现自启项".to_owned()),
            }
        }
        desktop::AutostartRequest::Disable => {
            match desktop::autostart_entry() {
                Some(command) if desktop::entry_targets(&command, &exe) => Err(fill!(
                    tr!("配置已写入，但注册表里的自启项还在：{}"),
                    command
                )),
                // 指向其它安装副本的项按约定不归本次操作删除。
                _ => Ok(String::new()),
            }
        }
    }
}

fn main() -> ExitCode {
    // 第一件事：把双击启动时 Windows 附赠的那个控制台窗口丢掉。
    // 必须排在 `setup_console_utf8` 之前——控制台一旦被释放，改代码页就没有意义了。
    detach_orphan_console();
    setup_console_utf8();
    // 安装版的数据全部跟着 exe 走：在日志系统打开旧日志之前先把旧 AppData/Pictures 数据搬进来。
    let migration = cuter_core::config::migrate_legacy_install_data();
    init_logging();
    for item in &migration {
        log::info!("安装目录数据迁移：{item}");
    }

    let cli = match parse_args(std::env::args().skip(1)) {
        Ok(cli) => cli,
        Err(err) => {
            eprintln!("参数错误：{err}");
            return ExitCode::from(2);
        }
    };

    if cli.help {
        print_help();
        return ExitCode::SUCCESS;
    }
    if cli.version {
        println!("cuter {}", cuter_core::VERSION);
        return ExitCode::SUCCESS;
    }

    // 必须在创建任何窗口之前设置 DPI 感知，否则 125%/150% 缩放下截出来的图会被拉伸
    setup_dpi_awareness();

    // 自检：验证"panic → 写进日志"这条链路。没有它，一个常驻托盘的程序崩溃之后
    // 我们只能说"应该有日志吧"，而没法证明。
    if cli.self_test_panic {
        log::info!("自检：接下来会故意 panic，用来确认崩溃现场确实写进了日志文件");
        panic!("Cuter 自检：这是一次故意的 panic（用 --self-test-panic 触发）");
    }

    // release 使用 panic=unwind：eframe/glow 的 WGL make_current 失败会从 winit 重新抛出 panic。
    // 捕获它并自动拉起一个干净托盘实例，避免 0xc0000409 硬崩后什么都不剩（或留下半死进程）。
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| dispatch(cli))) {
        Ok(code) => code,
        Err(_) => {
            log::error!("界面线程因内部错误退出；准备自动重启托盘进程");
            log::logger().flush();
            if logging::had_panic()
                && std::env::var_os("CUTER_PANIC_RESTARTED").is_none()
                && let Ok(exe) = std::env::current_exe()
            {
                match std::process::Command::new(exe)
                    .arg("--tray")
                    .env("CUTER_PANIC_RESTARTED", "1")
                    .spawn()
                {
                    Ok(child) => log::info!("已自动重启托盘进程 pid={}", child.id()),
                    Err(err) => log::error!("自动重启失败：{err}"),
                }
            }
            ExitCode::FAILURE
        }
    }
}

/// 按命令行参数选择无界面运维操作、无界面捕获或 GUI 启动。
fn dispatch(cli: Cli) -> ExitCode {
    // 隐藏的内部守护进程：在创建任何窗口/OpenGL 上下文之前处理，绝不能进 GUI 路径。
    if cli.power_helper {
        return power::run_power_helper();
    }
    // 安装器/卸载器用的无界面开关：改配置 + 注册表，然后退出（不开窗口、不进 GUI 路径）。
    if let Some(enabled) = cli.set_autostart {
        let request = if enabled {
            desktop::AutostartRequest::Enable
        } else {
            desktop::AutostartRequest::Disable
        };
        return report_exit(apply_autostart(request));
    }

    if cli.headless() {
        return report_exit(run_headless(&cli));
    }

    run_gui(cli)
}

/// 把无界面操作的结果翻译成进程退出码。
fn report_exit(result: Result<(), String>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("错误：{err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Cli, String> {
        parse_args(list.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn parses_flags() {
        let cli = args(&["--full", "--copy", "--out", "a.png"]).unwrap();
        assert!(cli.full && cli.copy);
        assert_eq!(cli.out.as_deref(), Some("a.png"));
        assert!(cli.headless());
    }

    #[test]
    fn parses_equals_form() {
        let cli = args(&["--out=b.png", "--region=1,2,3,4"]).unwrap();
        assert_eq!(cli.out.as_deref(), Some("b.png"));
        assert_eq!(cli.region.as_deref(), Some("1,2,3,4"));
    }

    #[test]
    fn rejects_conflicting_modes() {
        assert!(args(&["--full", "--monitor"]).is_err());
        assert!(args(&["--capture", "--region", "0,0,1,1"]).is_err());
    }

    #[test]
    fn rejects_missing_option_value() {
        assert!(args(&["--out"]).is_err());
        assert!(args(&["--region"]).is_err());
    }

    #[test]
    fn rejects_unknown_flag() {
        assert!(args(&["--nope"]).is_err());
    }

    #[test]
    fn gui_mode_is_not_headless() {
        let cli = args(&["--capture"]).unwrap();
        assert!(!cli.headless(), "--capture 应当走 GUI 路径");
    }

    #[test]
    fn output_flags_require_a_headless_capture_mode() {
        for bad in [
            vec!["--copy"],
            vec!["--out", "a.png"],
            vec!["--capture", "--copy"],
            vec!["--capture", "--out", "a.png"],
            vec!["--list-monitors", "--copy"],
            vec!["--list-monitors", "--out=a.png"],
        ] {
            assert!(args(&bad).is_err(), "{bad:?} 应当被拒绝");
        }
        for good in [
            vec!["--full", "--copy"],
            vec!["--monitor", "--out", "a.png"],
            vec!["--region", "0,0,2,2", "--out=b.png", "--copy"],
        ] {
            assert!(args(&good).is_ok(), "{good:?} 应当允许");
        }
    }

    #[test]
    fn headless_modes_reject_gui_only_switches() {
        for gui_only in [
            "--tray",
            "--pin",
            "--history",
            "--tray-menu",
            "--about",
            "--toggle-pins",
            "--next-pin-group",
            "--clear-pin-click-through",
        ] {
            let bad = ["--full", gui_only];
            assert!(args(&bad).is_err(), "{bad:?} 应当被拒绝");
        }
        assert!(args(&["--list-monitors", "--full"]).is_err());
        assert!(args(&["--list-monitors", "--capture"]).is_err());
        assert!(args(&["--list-monitors"]).is_ok());
    }

    #[test]
    fn pin_goes_through_gui_path() {
        let cli = args(&["--pin"]).unwrap();
        assert!(cli.pin);
        assert!(!cli.headless(), "--pin 需要 GUI（要创建贴图窗口）");
    }

    #[test]
    fn clear_pin_click_through_is_a_gui_activation() {
        let cli = args(&["--clear-pin-click-through"]).unwrap();
        assert!(cli.clear_pin_click_through);
        // 和 `--toggle-pins` 同一条路：要转交给活着的实例，所以走 GUI 路径而不是无界面子命令
        assert!(
            !cli.headless(),
            "--clear-pin-click-through 要把请求转交给运行中的实例"
        );
    }

    #[test]
    fn parse_region_accepts_comma_and_x_separators() {
        assert_eq!(
            parse_region("10,20,30,40").unwrap(),
            Rect::new(10, 20, 30, 40)
        );
        assert_eq!(
            parse_region("10,20,30x40").unwrap(),
            Rect::new(10, 20, 30, 40)
        );
        assert_eq!(
            parse_region(" -5 , -5 , 100 , 100 ").unwrap(),
            Rect::new(-5, -5, 100, 100)
        );
    }

    #[test]
    fn parse_region_rejects_malformed_input() {
        assert!(parse_region("1,2,3").is_err());
        assert!(parse_region("a,b,c,d").is_err());
        assert!(parse_region("1,2,0,10").is_err(), "宽为 0 应当报错");
        assert!(parse_region("1,2,10,-1").is_err(), "高为负应当报错");
    }

    fn temp_test_dir(tag: &str) -> std::path::PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "cuter-main-test-{tag}-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("创建临时目录");
        dir
    }

    #[test]
    fn next_unique_path_puts_the_sequence_before_the_extension() {
        let dir = std::path::Path::new("screenshots");
        assert_eq!(next_unique_path(dir, "shot.png", 0), dir.join("shot.png"));
        assert_eq!(next_unique_path(dir, "shot.png", 1), dir.join("shot_1.png"));
        assert_eq!(
            next_unique_path(dir, "name.with.dots.png", 12),
            dir.join("name.with.dots_12.png")
        );
        assert_eq!(next_unique_path(dir, "shot", 2), dir.join("shot_2"));
    }

    #[test]
    fn reserve_unique_path_skips_existing_files_without_overwriting_them() {
        let dir = temp_test_dir("existing");
        std::fs::write(dir.join("shot.png"), b"first").unwrap();
        std::fs::write(dir.join("shot_1.png"), b"second").unwrap();

        let (reserved, placeholder) = reserve_unique_path(&dir, "shot.png").expect("预占成功");
        assert_eq!(reserved, dir.join("shot_2.png"));
        assert_eq!(placeholder.metadata().unwrap().len(), 0);
        assert_eq!(
            std::fs::read(dir.join("shot.png")).unwrap(),
            b"first",
            "不能被同名输出截断"
        );
        assert_eq!(std::fs::read(dir.join("shot_1.png")).unwrap(), b"second");
        drop(placeholder);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reserve_unique_path_atomically_assigns_distinct_names_to_parallel_writers() {
        let dir = temp_test_dir("parallel");
        let (first_path, first_placeholder) =
            reserve_unique_path(&dir, "cuter.png").expect("第一个预占成功");
        // 模拟另一个进程在第一个发布者还没保存完时同时抢占。
        let (second_path, second_placeholder) =
            reserve_unique_path(&dir, "cuter.png").expect("第二个预占成功");
        let (third_path, third_placeholder) =
            reserve_unique_path(&dir, "cuter.png").expect("第三个预占成功");

        assert_eq!(first_path, dir.join("cuter.png"));
        assert_eq!(second_path, dir.join("cuter_1.png"));
        assert_eq!(third_path, dir.join("cuter_2.png"));
        assert!(first_path != second_path && second_path != third_path);
        assert!(first_placeholder.metadata().unwrap().len() == 0);
        assert!(second_placeholder.metadata().unwrap().len() == 0);
        assert!(third_placeholder.metadata().unwrap().len() == 0);
        drop((first_placeholder, second_placeholder, third_placeholder));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(windows)]
    fn nul_stdio_fallback_is_writable_and_not_itself_a_console_handle() {
        use std::io::Write as _;
        use std::os::windows::io::AsRawHandle;

        let mut file = open_nul_stdio_file().expect("应能打开 NUL 设备");
        file.write_all(b"cuter console fallback\n")
            .expect("写 NUL 应成功丢弃");
        file.flush().expect("刷新 NUL 应成功");
        let handle = windows::Win32::Foundation::HANDLE(file.as_raw_handle());
        assert!(
            !is_console_stdio_handle(handle),
            "NUL 是文件设备，FreeConsole 不会关闭它"
        );
    }
}
