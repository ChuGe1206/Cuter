//! 统一错误类型。

use std::path::PathBuf;

/// cuter-core 的错误类型。
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// 当前平台没有实现该功能。
    #[error("当前平台不支持该功能：{0}")]
    Unsupported(&'static str),

    /// Win32 API 返回失败。
    #[error("Win32 调用 {api} 失败（错误码 {code}）")]
    Win32 {
        /// 失败的 Win32 API 名称。
        api: &'static str,
        /// Win32 错误码（`GetLastError`）。
        code: u32,
    },

    /// 没有枚举到任何可用显示器。
    #[error("没有找到可用的显示器")]
    NoMonitor,

    /// 请求的显示器 id 不在当前桌面配置中。
    #[error("显示器不存在：{0}")]
    MonitorNotFound(u64),

    /// 捕获区域为空或与虚拟桌面没有交集。
    #[error("区域为空或完全落在屏幕之外：{0:?}")]
    EmptyRegion(crate::geom::Rect),

    /// 位图缓冲区长度与宽高推导出的期望值不一致。
    #[error("位图尺寸非法：{w}x{h}（期望缓冲区 {expected} 字节，实际 {actual} 字节）")]
    BadBufferSize {
        /// 位图宽度（像素）。
        w: u32,
        /// 位图高度（像素）。
        h: u32,
        /// 按宽高与像素格式计算的期望字节数。
        expected: usize,
        /// 实际传入的缓冲区字节数。
        actual: usize,
    },

    /// 图片格式名不在支持范围内。
    #[error("不支持的图片格式：{0}")]
    UnsupportedFormat(String),

    /// 无法从文件头或内容判断图片格式。
    #[error("无法识别的图片数据")]
    UnknownImageFormat,

    /// 文件读写失败并带有目标路径。
    #[error("文件 IO 失败 {path}：{source}")]
    Io {
        /// 出错的文件路径。
        path: PathBuf,
        /// 原始 IO 错误。
        #[source]
        source: std::io::Error,
    },

    /// 图片编解码失败。
    #[error("图片编解码失败：{0}")]
    Image(#[from] image::ImageError),

    /// TOML 配置解析失败。
    #[error("配置解析失败：{0}")]
    ConfigParse(#[from] toml::de::Error),

    /// TOML 配置序列化失败。
    #[error("配置序列化失败：{0}")]
    ConfigSerialize(#[from] toml::ser::Error),

    /// OCR 识别或结果解析失败。
    #[error("OCR 失败：{0}")]
    Ocr(String),

    /// 参数/状态不合法（不是 IO 也不是编解码问题）。
    #[error("{0}")]
    Invalid(String),

    /// 当前环境不满足条件，**换一条实现通常就行**（调用方应当回退）。
    ///
    /// 典型场景：RDP 会话 / 被别的录屏程序独占时拿不到 DXGI 桌面复制、
    /// 桌面复制遇到 `ACCESS_LOST`、冷启动时一直 `WAIT_TIMEOUT`。
    /// 与 [`Error::Unsupported`] 的区别：那个是"这个平台/功能根本没实现"，这个只是"这会儿不行"。
    #[error("当前环境不可用：{0}")]
    Unavailable(String),

    /// WinRT（`Windows.*` 命名空间）调用失败。
    ///
    /// 单独一个变体是为了让 `?` 能直接作用在 WinRT 调用上，同时保留原始 HRESULT——
    /// 排查「OCR 语言组件没装」这类问题时，`0x80070002` 之类的错误码是有用信息，
    /// 丢掉它只会让人一头雾水。
    #[cfg(windows)]
    #[error("WinRT 调用失败：{0}")]
    WinRt(#[from] windows::core::Error),
}

impl Error {
    /// 把 `std::io::Error` 附加路径上下文。
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

/// 便捷别名。
pub type Result<T> = std::result::Result<T, Error>;
