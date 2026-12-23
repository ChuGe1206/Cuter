//! 截图历史：原图 + 缩略图的本地缓存。
//!
//! ## 为什么原图也要落盘
//!
//! `docs/HANDOFF.md` 第 8 节给过三个现实约束，这里逐条对应：
//!
//! 1. **只存缩略图不行**：面板里的「再复制一次 / 再贴一次」会拿到一张缩小的图——
//!    等于把用户的图悄悄降质了，这是不能接受的；
//! 2. **只存内存不行**：30 张 4K 位图就是 ~1 GB，直接违反本项目的硬约束；
//! 3. **存原图又会让用户惊讶磁盘占用** → 所以面板里必须把**张数、总字节数**摆出来，
//!    并且「清空历史」和「打开历史目录」都必须一键可达。
//!
//! 另外：历史里**只会有你自己的截图**，不会进剪贴板里贴进来的图（那是另一条路径），
//! 这一点写在面板的说明里。
//!
//! ## 目录布局（`Config::data_dir()/history`）
//!
//! ```text
//! index.toml        条目清单（id / 时间 / 尺寸 / 字节数），原子写入
//! images/<id>.png   原图，无损 PNG
//! thumbs/<id>.png   缩略图，宽不超过 `thumb_width`
//! ```
//!
//! 清单与文件不一致时**以文件为准**：清单里指向的文件已经不在了，就把这条丢掉
//! （用户手动删过目录、或者上次写到一半断电）。反过来，目录里有孤儿文件也不去扫——
//! 那会让"打开历史面板"变成一次目录遍历。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::frame::{Frame, ImageFormat};
use crate::geom::Size;

/// 清单文件名。
pub const INDEX_FILE: &str = "index.toml";
/// 原图目录。
pub const IMAGES_DIR: &str = "images";
/// 缩略图目录。
pub const THUMBS_DIR: &str = "thumbs";

/// 原子 rename 遇到瞬时冲突时的最大尝试次数。
const RENAME_MAX_ATTEMPTS: u32 = 80;
/// 前多少次尝试立即重试、不等待（之后每次多等 1 ms）。
const RENAME_BACKOFF_GRACE_ATTEMPTS: u32 = 7;
/// 单次重试等待的上限（毫秒）。
const RENAME_BACKOFF_MAX_MS: u32 = 8;
/// Win32 `ERROR_ACCESS_DENIED`。
const WIN32_ERROR_ACCESS_DENIED: i32 = 5;
/// Win32 `ERROR_SHARING_VIOLATION`。
const WIN32_ERROR_SHARING_VIOLATION: i32 = 32;
/// Win32 `ERROR_LOCK_VIOLATION`。
const WIN32_ERROR_LOCK_VIOLATION: i32 = 33;
/// 生成唯一临时/备份文件名时的最大尝试次数。
const MAX_UNIQUE_NAME_ATTEMPTS: u32 = 1_000;

/// 一条历史记录。**只存元数据**：图在磁盘上，按 id 找。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// 进程内单调递增的历史记录编号。
    pub id: u64,
    /// Unix 秒。排序与清理用它，与时区无关。
    pub created: u64,
    /// 本地时间的显示文本（`YYYY-MM-DD HH:MM:SS`）。存下来是为了让"这张图是什么时候截的"
    /// 在换了时区之后仍然显示当时的时间，也省得 UI 层再引一套时间格式化。
    pub created_text: String,
    /// 原图宽度（像素）。
    pub width: u32,
    /// 原图高度（像素）。
    pub height: u32,
    /// 原图字节数（面板显示占用用，不必每次去问文件系统）。
    pub bytes: u64,
}

impl HistoryEntry {
    /// 原图路径。
    #[must_use]
    pub fn image_path(&self, root: &Path) -> PathBuf {
        root.join(IMAGES_DIR).join(format!("{}.png", self.id))
    }

    /// 缩略图路径。
    #[must_use]
    pub fn thumb_path(&self, root: &Path) -> PathBuf {
        root.join(THUMBS_DIR).join(format!("{}.png", self.id))
    }

    /// 人类可读的尺寸文本（`1920×1080`）。
    #[must_use]
    pub fn size_text(&self) -> String {
        format!("{}×{}", self.width, self.height)
    }

    /// 人类可读的占用文本（`1.2 MB` / `340 KB`）。
    #[must_use]
    pub fn bytes_text(&self) -> String {
        human_bytes(self.bytes)
    }
}

/// 把字节数写成好读的文本。
#[must_use]
pub fn human_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let value = bytes as f64;
    if value < KB {
        format!("{bytes} B")
    } else if value < KB * KB {
        format!("{:.0} KB", value / KB)
    } else {
        format!("{:.1} MB", value / (KB * KB))
    }
}

/// 磁盘上的历史缓存。
#[derive(Debug, Clone)]
pub struct HistoryStore {
    root: PathBuf,
    /// 新的在前。
    entries: Vec<HistoryEntry>,
    /// 清单来自更高版本或当前无法安全迁移时，整个 store 只读，绝不覆盖用户数据。
    read_only_reason: Option<String>,
}

/// 清单文件的内容。
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Index {
    version: u32,
    entries: Vec<HistoryEntry>,
}

/// 当前清单版本。将来改格式时用它做迁移，而不是"读不动就当空的"。
const INDEX_VERSION: u32 = 1;

/// [`HistoryStore::add`] 的入参：要保存的帧、保留上限与时间元数据。
#[derive(Debug, Clone)]
pub struct HistoryInsert<'a> {
    /// 要记录的原图。
    pub frame: &'a Frame,
    /// 最多保留多少条；`0` 表示历史关闭，直接拒绝写入。
    pub limit: usize,
    /// 缩略图最大宽度（像素）。
    pub thumb_width: u32,
    /// 记录时间（Unix 秒）。
    pub created: u64,
    /// 本地时间的显示文本（`YYYY-MM-DD HH:MM:SS`）。
    pub created_text: String,
}

/// 清单字节的解析结果。
enum ParsedIndex {
    /// 当前格式的条目。
    Entries(Vec<HistoryEntry>),
    /// 版本比本程序新：保留已知条目只读展示。
    FutureVersion {
        version: i64,
        entries: Vec<HistoryEntry>,
    },
    /// 清单损坏及原因。
    Corrupt(String),
}

/// 已分配 id 的一次新增写入。
struct PendingEntry<'a> {
    frame: &'a Frame,
    entry: HistoryEntry,
    limit: usize,
    thumb_width: u32,
}

/// 解析清单字节：先探查 version，再按当前格式反序列化 entries。
fn parse_index(bytes: &[u8]) -> ParsedIndex {
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(err) => return ParsedIndex::Corrupt(format!("清单不是合法 UTF-8：{err}")),
    };
    let value: toml::Value = match toml::from_str(text) {
        Ok(value) => value,
        Err(err) => return ParsedIndex::Corrupt(format!("清单不是合法 TOML：{err}")),
    };
    // 先只探查 version，再按当前格式反序列化 entries：
    // 这样即使未来版本改了条目结构也能识别为只读，不会被当成“坏文件”迁移。
    if let Some(version) = value.get("version").and_then(toml::Value::as_integer)
        && version > i64::from(INDEX_VERSION)
    {
        let entries = toml::from_str::<Index>(text)
            .map(|index| index.entries)
            .unwrap_or_default();
        return ParsedIndex::FutureVersion { version, entries };
    }
    match toml::from_str::<Index>(text) {
        Ok(index) => ParsedIndex::Entries(index.entries),
        Err(err) => ParsedIndex::Corrupt(format!("清单结构不兼容：{err}")),
    }
}

/// 读取清单并处理损坏/未来版本；返回条目与只读原因。
fn load_index(root: &Path, index_path: &Path) -> (Vec<HistoryEntry>, Option<String>) {
    let bytes = match std::fs::read(index_path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return (Vec::new(), None),
        Err(err) => {
            let reason = format!("读取历史清单 {} 失败：{err}", index_path.display());
            log::warn!("{reason}；本次按只读空历史打开，避免覆盖原清单");
            return (Vec::new(), Some(reason));
        }
        Ok(bytes) => bytes,
    };
    match parse_index(&bytes) {
        ParsedIndex::Entries(entries) => (entries, None),
        ParsedIndex::FutureVersion { version, entries } => {
            let reason = format!("历史清单版本 {version} 比本程序支持的 {INDEX_VERSION} 新");
            log::warn!("{reason}；保留原清单并只读打开");
            (entries, Some(reason))
        }
        ParsedIndex::Corrupt(reason) => handle_corrupt_index(root, &bytes, &reason),
    }
}

/// 损坏清单的备用处理：能备份就备份后从空历史继续，否则只读打开。
fn handle_corrupt_index(
    root: &Path,
    bytes: &[u8],
    reason: &str,
) -> (Vec<HistoryEntry>, Option<String>) {
    match quarantine_corrupt_index(root, bytes) {
        Ok(backup) => {
            log::warn!(
                "读取历史清单失败（{reason}），原清单已备份到 {}，本次从空历史继续",
                backup.display()
            );
            (Vec::new(), None)
        }
        Err(backup_err) => {
            let reason = format!(
                "历史清单不可用（{reason}），且备份到 {} 失败：{backup_err}",
                root.join(INDEX_FILE).display()
            );
            log::warn!("{reason}；本次只读打开，不覆盖原清单");
            (Vec::new(), Some(reason))
        }
    }
}

impl HistoryStore {
    /// 打开（必要时创建）历史目录并读回清单。
    ///
    /// 构造函数本身永不失败：
    /// * 清单不存在：空历史，后续可写；
    /// * 清单损坏：先把原始字节备份到 `index.toml.broken-<时间>-<pid>`，再从空历史继续；
    ///   备份失败则整个 store 只读，避免覆盖唯一一份原始清单；
    /// * 清单版本比本程序新：保留文件并只读打开，`add`/`remove`/`clear`/`apply_limit` 都拒绝写入。
    ///
    /// 写入时即便清单为空，也会避开磁盘上已有的 `images/<id>.png` / `thumbs/<id>.png` 编号，
    /// 所以损坏清单不再意味着下一张截图会覆盖旧图。
    #[must_use]
    pub fn open(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let index_path = root.join(INDEX_FILE);
        let (mut entries, read_only_reason) = load_index(&root, &index_path);
        // 以文件为准：清单里指向的文件没了就把这条丢掉。
        let before = entries.len();
        entries.retain(|entry| entry.image_path(&root).is_file());
        if entries.len() != before {
            log::info!(
                "历史清单里有 {} 条的图已经不在磁盘上，已丢弃",
                before - entries.len()
            );
        }
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.id));
        Self {
            root,
            entries,
            read_only_reason,
        }
    }

    /// 历史目录。
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// 全部条目（新的在前）。
    #[must_use]
    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    /// 张数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// 是否没有任何历史条目。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 占用字节总数。
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.entries.iter().map(|entry| entry.bytes).sum()
    }

    /// 按 id 找条目。
    #[must_use]
    pub fn find(&self, id: u64) -> Option<&HistoryEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// 清单来自更高版本或无法安全备份时，store 只读。
    #[must_use]
    pub fn is_read_only(&self) -> bool {
        self.read_only_reason.is_some()
    }

    fn ensure_writable(&self) -> Result<()> {
        if let Some(reason) = &self.read_only_reason {
            return Err(Error::Invalid(format!("历史当前只读：{reason}")));
        }
        Ok(())
    }

    /// 下一个不与内存条目或磁盘上任何 `<数字>.png` 冲突的 id。
    ///
    /// 清单丢失/损坏时内存可能为空，但旧原图、缩略图仍在磁盘上；只看 `entries`
    /// 会让 id 从 1 重新开始并覆盖用户唯一的旧图。
    fn next_id(&self) -> Result<u64> {
        let mut max_id = self.entries.iter().map(|entry| entry.id).max().unwrap_or(0);
        for dir_name in [IMAGES_DIR, THUMBS_DIR] {
            let dir = self.root.join(dir_name);
            let reader = match std::fs::read_dir(&dir) {
                Ok(reader) => reader,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                Err(err) => return Err(Error::io(&dir, err)),
            };
            for entry in reader {
                let entry = entry.map_err(|err| Error::io(&dir, err))?;
                let path = entry.path();
                let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                    continue;
                };
                if let Ok(id) = stem.parse::<u64>() {
                    max_id = max_id.max(id);
                }
            }
        }
        max_id
            .checked_add(1)
            .ok_or_else(|| Error::Invalid("历史条目编号已耗尽，无法再安全分配新 id".to_owned()))
    }

    /// 追加一条：写原图 + 缩略图 + 清单，并按 `limit` 淘汰最旧的。
    ///
    /// `limit == 0` 表示不保留历史，此时什么都不写（调用方本来就该先看配置）。
    ///
    /// 提交顺序是“写新文件 → 原子持久化新清单 → 提交内存并删除被淘汰文件”。
    /// 清单写入失败时，新文件会被清理，内存条目与旧文件保持原样。
    pub fn add(&mut self, insert: HistoryInsert<'_>) -> Result<HistoryEntry> {
        let HistoryInsert {
            frame,
            limit,
            thumb_width,
            created,
            created_text,
        } = insert;
        if limit == 0 || frame.is_empty() {
            return Err(Error::Invalid("历史已关闭或图片为空".to_owned()));
        }
        self.ensure_writable()?;
        self.ensure_dirs()?;

        let id = self.next_id()?;
        let entry_template = HistoryEntry {
            id,
            created,
            created_text,
            width: frame.width(),
            height: frame.height(),
            bytes: 0, // 写完才知道（PNG 是压缩的）
        };

        let image_path = entry_template.image_path(&self.root);
        let thumb_path = entry_template.thumb_path(&self.root);
        let result = self.commit_entry(PendingEntry {
            frame,
            entry: entry_template,
            limit,
            thumb_width,
        });

        match result {
            Ok((entry, next_entries, evicted)) => {
                self.entries = next_entries;
                delete_evicted(&self.root, &evicted);
                Ok(entry)
            }
            Err(err) => {
                // 新 id 不会与既有条目/文件冲突；失败时清理本次可能写了一半的新文件。
                remove_file(&image_path);
                remove_file(&thumb_path);
                Err(err)
            }
        }
    }

    /// 确保原图目录与缩略图目录存在。
    fn ensure_dirs(&self) -> Result<()> {
        std::fs::create_dir_all(self.root.join(IMAGES_DIR))
            .map_err(|e| Error::io(&self.root, e))?;
        std::fs::create_dir_all(self.root.join(THUMBS_DIR))
            .map_err(|e| Error::io(&self.root, e))?;
        Ok(())
    }

    /// 写入原图与缩略图并原子提交新清单；成功后才允许外层删除被淘汰的文件。
    fn commit_entry(
        &self,
        pending: PendingEntry<'_>,
    ) -> Result<(HistoryEntry, Vec<HistoryEntry>, Vec<HistoryEntry>)> {
        let PendingEntry {
            frame,
            entry: entry_template,
            limit,
            thumb_width,
        } = pending;
        let image_path = entry_template.image_path(&self.root);
        let thumb_path = entry_template.thumb_path(&self.root);
        frame.save_as(&image_path, ImageFormat::Png)?;
        let bytes = std::fs::metadata(&image_path).map(|m| m.len()).unwrap_or(0);
        let entry = HistoryEntry {
            bytes,
            ..entry_template
        };

        // 缩略图失败不该让整条记录失败：面板大不了显示占位符，
        // 但"再复制一次"用的是原图，功能不受影响。
        let thumb = frame.resized(
            thumb_size(frame.size(), thumb_width),
            image::imageops::FilterType::Triangle,
        );
        if let Err(err) = thumb.save_as(&thumb_path, ImageFormat::Png) {
            log::warn!("写历史缩略图失败（面板会退回占位符）：{err}");
            remove_file(&thumb_path);
        }

        let mut next_entries = self.entries.clone();
        next_entries.insert(0, entry.clone());
        let evicted = if next_entries.len() > limit {
            next_entries.split_off(limit)
        } else {
            Vec::new()
        };
        // 新清单先落盘成功，再允许删除任何旧文件。失败时由外层清理新文件。
        Self::save_index_entries(&self.root, &next_entries)?;
        Ok((entry, next_entries, evicted))
    }

    /// 删除一条：先持久化不含它的新清单，成功后再删除磁盘上的两个文件。
    pub fn remove(&mut self, id: u64) -> Result<()> {
        self.ensure_writable()?;
        let Some(entry) = self.find(id).cloned() else {
            return Ok(());
        };
        let mut next_entries = self.entries.clone();
        next_entries.retain(|entry| entry.id != id);
        Self::save_index_entries(&self.root, &next_entries)?;
        self.entries = next_entries;
        remove_file(&entry.image_path(&self.root));
        remove_file(&entry.thumb_path(&self.root));
        Ok(())
    }

    /// 清空历史（整个目录，包括孤儿文件——这是"一键清空"该有的语义）。
    pub fn clear(&mut self) -> Result<()> {
        self.ensure_writable()?;
        if self.root.exists() {
            std::fs::remove_dir_all(&self.root).map_err(|e| Error::io(&self.root, e))?;
        }
        self.entries.clear();
        // 目录整个删掉之后清单也没了；下次 add 会重建。
        Ok(())
    }

    /// 把现有历史收敛到最多 `limit` 条（`0` 表示全部淘汰）。
    ///
    /// 与 `add` 一样先原子保存新清单，成功后才删除被淘汰的原图/缩略图并提交内存；
    /// 清单保存失败时旧文件和内存条目都保持原样。
    pub fn apply_limit(&mut self, limit: usize) -> Result<()> {
        self.ensure_writable()?;
        if self.entries.len() <= limit {
            return Ok(());
        }
        let mut next_entries = self.entries.clone();
        let evicted = next_entries.split_off(limit);
        Self::save_index_entries(&self.root, &next_entries)?;
        self.entries = next_entries;
        delete_evicted(&self.root, &evicted);
        Ok(())
    }

    /// 读回原图。
    pub fn load_image(&self, id: u64) -> Result<Frame> {
        let entry = self
            .find(id)
            .ok_or_else(|| Error::Invalid(format!("历史里没有 id={id} 这一条")))?;
        let path = entry.image_path(&self.root);
        let bytes = std::fs::read(&path).map_err(|e| Error::io(&path, e))?;
        Frame::decode(&bytes)
    }

    /// 读回缩略图的 RGBA（面板用）。
    ///
    /// 返回 `None` 表示这张缩略图没了（或坏了）——面板画占位符，不报错。
    #[must_use]
    pub fn load_thumb_rgba(&self, id: u64) -> Option<(u32, u32, Vec<u8>)> {
        let entry = self.find(id)?;
        let bytes = std::fs::read(entry.thumb_path(&self.root)).ok()?;
        let frame = Frame::decode(&bytes).ok()?;
        Some((frame.width(), frame.height(), frame.into_data()))
    }

    /// 原子写入清单（和配置文件同一套做法：临时文件 + rename）。
    fn save_index_entries(root: &Path, entries: &[HistoryEntry]) -> Result<()> {
        if entries.is_empty() && !root.exists() {
            return Ok(());
        }
        std::fs::create_dir_all(root).map_err(|e| Error::io(root, e))?;
        let index = Index {
            version: INDEX_VERSION,
            entries: entries.to_vec(),
        };
        let text = toml::to_string_pretty(&index)?;
        let path = root.join(INDEX_FILE);
        write_atomically(&path, text.as_bytes()).map_err(|e| Error::io(&path, e))
    }
}

/// 删除一批已从清单提交中淘汰的条目；删除失败只留下不可见的孤儿文件，不回滚新清单。
fn delete_evicted(root: &Path, evicted: &[HistoryEntry]) {
    for entry in evicted {
        log::debug!("历史超出上限或已裁剪，淘汰 id={}", entry.id);
        remove_file(&entry.image_path(root));
        remove_file(&entry.thumb_path(root));
    }
}

/// 把无法解析的清单原始字节另存到同目录，成功后才移除原位置。
///
/// 用 `create_new` 独占创建备份文件，绝不覆盖更早的损坏备份。返回 `Err` 时调用方
/// 会把 store 标为只读，不会改写原清单或旧图。
fn quarantine_corrupt_index(root: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write as _;

    let source = root.join(INDEX_FILE);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    for attempt in 0..MAX_UNIQUE_NAME_ATTEMPTS {
        let suffix = if attempt == 0 {
            format!("{stamp}-{pid}")
        } else {
            format!("{stamp}-{pid}-{attempt}")
        };
        let backup = root.join(format!("{INDEX_FILE}.broken-{suffix}"));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        let mut file = match options.open(&backup) {
            Ok(file) => file,
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        };
        let written = (|| -> std::io::Result<()> {
            file.write_all(bytes)?;
            file.sync_all()
        })();
        drop(file);
        if let Err(err) = written {
            remove_file(&backup);
            return Err(err);
        }
        if let Err(err) = std::fs::remove_file(&source) {
            remove_file(&backup);
            return Err(err);
        }
        return Ok(backup);
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "无法生成不与旧备份冲突的文件名",
    ))
}

/// 按最大宽度算缩略图尺寸（等比，至少 1 像素）。
#[must_use]
pub fn thumb_size(size: Size, max_width: u32) -> Size {
    let max_width = max_width.max(1);
    if size.w <= max_width || size.w == 0 {
        return size;
    }
    let height = ((u64::from(size.h) * u64::from(max_width)) / u64::from(size.w)).max(1);
    Size::new(max_width, height as u32)
}

fn remove_file(path: &Path) {
    if let Err(err) = std::fs::remove_file(path)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!("删除历史文件失败（{}）：{err}", path.display());
    }
}

/// 原子写文件：与配置层同一套做法，但历史清单是独立模块，保留自己的唯一临时文件实现。
///
/// 临时文件名带 pid、进程内递增序号、纳秒时间戳，并在目标同目录 `create_new`；
/// 并发写同一路径时各自写各自的临时文件，失败只清理自己的那个。
/// 提交阶段若在 Windows 上遇到短暂的 ACCESS_DENIED / SHARING_VIOLATION，会对同一个
/// 已落盘临时文件短暂有限重试 `rename`，不改变原子覆盖语义。
fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;

    let (tmp, mut file) = create_unique_temp_file(path)?;
    let result = (|| -> std::io::Result<()> {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        rename_replacing(&tmp, path)
    })();
    if result.is_err() {
        remove_file(&tmp);
    }
    result
}

/// 只在 Windows 的瞬时共享冲突上重试 `rename`；每次重试都复用并保留同一个已落盘的临时文件。
fn rename_replacing(from: &Path, to: &Path) -> std::io::Result<()> {
    for attempt in 0..RENAME_MAX_ATTEMPTS {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(err) if attempt + 1 < RENAME_MAX_ATTEMPTS && is_transient_rename_conflict(&err) => {
                let backoff_ms = attempt
                    .saturating_sub(RENAME_BACKOFF_GRACE_ATTEMPTS)
                    .min(RENAME_BACKOFF_MAX_MS);
                if backoff_ms == 0 {
                    std::thread::yield_now();
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(u64::from(backoff_ms)));
                }
            }
            Err(err) => return Err(err),
        }
    }
    unreachable!("最后一次 rename 失败会直接返回错误")
}

fn is_transient_rename_conflict(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::Interrupted {
        return true;
    }
    #[cfg(windows)]
    {
        // ERROR_ACCESS_DENIED=5、ERROR_SHARING_VIOLATION=32、ERROR_LOCK_VIOLATION=33。
        // Rust 对其中部分错误的 ErrorKind 映射会随版本变化，所以同时检查原始 Win32 码。
        if err.kind() == std::io::ErrorKind::PermissionDenied {
            return true;
        }
        matches!(
            err.raw_os_error(),
            Some(
                WIN32_ERROR_ACCESS_DENIED
                    | WIN32_ERROR_SHARING_VIOLATION
                    | WIN32_ERROR_LOCK_VIOLATION
            )
        )
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// 在目标同目录独占创建一个唯一临时文件，返回路径和已打开的文件句柄。
fn create_unique_temp_file(path: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    use std::sync::atomic::{AtomicU64, Ordering};

    let file_name = path.file_name().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "原子写目标没有文件名，无法在同一目录创建临时文件",
        )
    })?;
    let parent = path.parent().unwrap_or_else(|| Path::new(""));
    let pid = std::process::id();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);
    for _ in 0..MAX_UNIQUE_NAME_ATTEMPTS {
        let sequence = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let mut temp_name = file_name.to_os_string();
        temp_name.push(format!(".{pid}.{sequence}.{stamp}.tmp"));
        let temp_path = parent.join(temp_name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
        {
            Ok(file) => return Ok((temp_path, file)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "无法生成不与已有临时文件冲突的文件名",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Size;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cuter-history-test-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn frame(w: u32, h: u32, shade: u8) -> Frame {
        Frame::filled(Size::new(w, h), [shade, shade, shade, 255])
    }

    fn insert<'a>(
        frame: &'a Frame,
        limit: usize,
        thumb_width: u32,
        created: u64,
        created_text: &str,
    ) -> HistoryInsert<'a> {
        HistoryInsert {
            frame,
            limit,
            thumb_width,
            created,
            created_text: created_text.to_owned(),
        }
    }

    fn add(store: &mut HistoryStore, w: u32, h: u32, shade: u8, limit: usize) {
        store
            .add(insert(
                &frame(w, h, shade),
                limit,
                240,
                1_700_000_000,
                "2026-09-29 20:00:00",
            ))
            .expect("写入历史");
    }

    fn temp_files_in(root: &Path) -> Vec<String> {
        std::fs::read_dir(root)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect()
    }

    #[test]
    fn add_writes_image_thumb_and_index() {
        let root = temp_root("add");
        let mut store = HistoryStore::open(&root);
        let entry = store
            .add(insert(
                &frame(800, 600, 10),
                5,
                240,
                1_700_000_000,
                "2026-09-29 20:00:00",
            ))
            .unwrap();

        assert!(entry.image_path(&root).is_file(), "原图必须落盘");
        assert!(entry.thumb_path(&root).is_file(), "缩略图必须落盘");
        assert!(root.join(INDEX_FILE).is_file(), "清单必须落盘");
        assert_eq!(entry.width, 800);
        assert_eq!(entry.height, 600);
        assert!(entry.bytes > 0, "字节数要真去量文件");

        // 重新打开：内容和刚才一致（清单能读回来）
        let reopened = HistoryStore::open(&root);
        assert_eq!(reopened.len(), 1);
        assert_eq!(reopened.entries()[0], entry);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn newest_first_and_pruned_to_limit() {
        let root = temp_root("prune");
        let mut store = HistoryStore::open(&root);
        for i in 0..5 {
            add(&mut store, 100, 100, i * 10, 3);
        }
        assert_eq!(store.len(), 3, "上限 3 就只能留 3 条");
        let ids: Vec<u64> = store.entries().iter().map(|e| e.id).collect();
        assert_eq!(ids, vec![5, 4, 3], "保留最新的，且新的在前");
        // 被淘汰的图必须真的删掉，否则磁盘会一直涨
        assert!(!root.join(IMAGES_DIR).join("1.png").exists());
        assert!(!root.join(IMAGES_DIR).join("2.png").exists());
        assert!(root.join(IMAGES_DIR).join("3.png").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn zero_limit_writes_nothing() {
        let root = temp_root("zero");
        let mut store = HistoryStore::open(&root);
        assert!(store.add(insert(&frame(10, 10, 1), 0, 240, 0, "")).is_err());
        assert!(store.is_empty());
        assert!(!root.exists(), "关闭历史时不该建目录");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn removing_a_missing_image_drops_the_entry_on_open() {
        let root = temp_root("missing");
        let mut store = HistoryStore::open(&root);
        add(&mut store, 100, 100, 1, 5);
        add(&mut store, 100, 100, 2, 5);
        // 用户手动删掉其中一张原图
        std::fs::remove_file(root.join(IMAGES_DIR).join("1.png")).unwrap();

        let reopened = HistoryStore::open(&root);
        assert_eq!(reopened.len(), 1, "文件没了的那条要被丢掉");
        assert_eq!(reopened.entries()[0].id, 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn remove_and_clear_delete_files() {
        let root = temp_root("clear");
        let mut store = HistoryStore::open(&root);
        add(&mut store, 100, 100, 1, 5);
        add(&mut store, 100, 100, 2, 5);

        store.remove(1).unwrap();
        assert_eq!(store.len(), 1);
        assert!(!root.join(IMAGES_DIR).join("1.png").exists());

        store.clear().unwrap();
        assert!(store.is_empty());
        assert!(
            !root.exists(),
            "清空 = 连目录一起清掉（否则会留下孤儿文件）"
        );
    }

    #[test]
    fn image_roundtrips_byte_for_byte() {
        let root = temp_root("roundtrip");
        let mut store = HistoryStore::open(&root);
        let original = frame(64, 32, 77);
        store.add(insert(&original, 3, 240, 0, "")).unwrap();
        let back = store.load_image(1).unwrap();
        assert_eq!(back.size(), original.size());
        assert_eq!(
            back.data(),
            original.data(),
            "历史里的原图必须与截图逐字节一致"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn thumb_size_keeps_aspect_and_never_upscales() {
        assert_eq!(thumb_size(Size::new(1920, 1080), 240), Size::new(240, 135));
        assert_eq!(thumb_size(Size::new(100, 50), 240), Size::new(100, 50));
        // 极端长条也不能退化成 0 高
        assert_eq!(thumb_size(Size::new(4000, 3), 240).h, 1);
    }

    #[test]
    fn thumb_is_actually_smaller() {
        let root = temp_root("thumb");
        let mut store = HistoryStore::open(&root);
        let entry = store
            .add(insert(&frame(1200, 800, 33), 5, 240, 0, ""))
            .unwrap();
        let (w, h, rgba) = store.load_thumb_rgba(entry.id).expect("缩略图能读回");
        assert_eq!((w, h), (240, 160));
        assert_eq!(rgba.len(), (240 * 160 * 4) as usize);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn total_bytes_and_human_text() {
        let root = temp_root("bytes");
        let mut store = HistoryStore::open(&root);
        add(&mut store, 200, 200, 1, 5);
        assert!(store.total_bytes() > 0);
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(2048), "2 KB");
        assert_eq!(human_bytes(3 * 1024 * 1024), "3.0 MB");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupt_index_falls_back_to_empty_history() {
        let root = temp_root("corrupt");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(INDEX_FILE), "这不是 TOML").unwrap();
        let store = HistoryStore::open(&root);
        assert!(store.is_empty(), "清单坏了也不能让程序起不来");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupt_index_is_backed_up_and_add_does_not_overwrite_old_images() {
        let root = temp_root("corrupt-preserve");
        let old_path = root.join(IMAGES_DIR).join("1.png");
        frame(32, 24, 7)
            .save_as(&old_path, ImageFormat::Png)
            .unwrap();
        let old_bytes = std::fs::read(&old_path).unwrap();
        let corrupt = b"version = 1\nentries = [ this is not valid toml".to_vec();
        std::fs::write(root.join(INDEX_FILE), &corrupt).unwrap();

        let mut store = HistoryStore::open(&root);
        assert!(
            store.is_empty(),
            "损坏清单仍应能打开（从备份恢复线索，而不是拒绝启动）"
        );
        assert!(!store.is_read_only(), "已成功备份后应允许继续写入新条目");
        let backups: Vec<PathBuf> = std::fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("index.toml.broken-"))
            })
            .collect();
        assert_eq!(backups.len(), 1, "损坏 index 必须有唯一一份原始字节备份");
        assert_eq!(std::fs::read(&backups[0]).unwrap(), corrupt);
        assert!(
            !root.join(INDEX_FILE).exists(),
            "坏清单已移入备份，不留在会覆盖的位置"
        );

        let entry = store
            .add(insert(
                &frame(40, 30, 99),
                5,
                240,
                1_700_000_001,
                "2026-09-29 20:00:01",
            ))
            .unwrap();
        assert_eq!(entry.id, 2, "磁盘已有 images/1.png，新 id 必须跳过 1");
        assert_eq!(
            std::fs::read(&old_path).unwrap(),
            old_bytes,
            "旧原图绝不能被子条目覆盖"
        );
        assert!(root.join(IMAGES_DIR).join("2.png").is_file());
        assert!(root.join(THUMBS_DIR).join("2.png").is_file());
        assert!(
            HistoryStore::open(&root)
                .entries()
                .iter()
                .any(|item| item.id == 2)
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn future_index_is_read_only_and_never_overwritten() {
        let root = temp_root("future");
        let old_path = root.join(IMAGES_DIR).join("1.png");
        frame(32, 24, 9)
            .save_as(&old_path, ImageFormat::Png)
            .unwrap();
        let old_bytes = std::fs::read(&old_path).unwrap();
        // 未来版本改掉了 entries 形状：即使当前 Index 结构反序列化不了，也必须先识别 version。
        let future_index = b"version = 2\nentries = \"future-schema\"\n".to_vec();
        let index_path = root.join(INDEX_FILE);
        std::fs::write(&index_path, &future_index).unwrap();

        let mut store = HistoryStore::open(&root);
        assert!(store.is_read_only(), "未来版本清单必须只读打开");
        assert!(store.entries().is_empty());

        let err = store
            .add(insert(&frame(16, 16, 1), 5, 240, 0, ""))
            .unwrap_err();
        assert!(
            err.to_string().contains("只读"),
            "add 应明确拒绝写入：{err}"
        );
        assert!(store.apply_limit(0).is_err());
        assert!(store.remove(1).is_err());
        assert!(store.clear().is_err());

        assert_eq!(std::fs::read(&index_path).unwrap(), future_index);
        assert_eq!(std::fs::read(&old_path).unwrap(), old_bytes);
        assert!(HistoryStore::open(&root).is_read_only());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn failed_index_commit_keeps_old_entries_files_and_cleans_new_files() {
        let root = temp_root("commit-failure");
        let mut store = HistoryStore::open(&root);
        for i in 0..3 {
            add(&mut store, 64, 48, i * 10, 5);
        }
        let before_entries = store.entries().to_vec();
        let index_before = std::fs::read(root.join(INDEX_FILE)).unwrap();
        let old_files: Vec<(PathBuf, Vec<u8>)> = store
            .entries()
            .iter()
            .flat_map(|entry| [entry.image_path(&root), entry.thumb_path(&root)])
            .map(|path| {
                let bytes = std::fs::read(&path).unwrap();
                (path, bytes)
            })
            .collect();

        // 把原清单暂存到旁边，并在原位置放一个同名目录：唯一临时文件仍能正常写入，
        // 但最后的 rename 无法用文件替换目录，从而确定性触发提交失败。
        let parked_index = root.join("index.toml.parked-before-failure");
        std::fs::rename(root.join(INDEX_FILE), &parked_index).unwrap();
        std::fs::create_dir(root.join(INDEX_FILE)).unwrap();
        let err = store
            .add(insert(
                &frame(72, 56, 200),
                2,
                240,
                1_700_000_002,
                "2026-09-29 20:00:02",
            ))
            .unwrap_err();
        assert!(!err.to_string().is_empty());

        assert_eq!(
            store.entries(),
            before_entries.as_slice(),
            "失败不得提交内存条目"
        );
        for (path, bytes) in &old_files {
            assert_eq!(
                &std::fs::read(path).unwrap(),
                bytes,
                "失败不得删除旧文件：{}",
                path.display()
            );
        }
        assert_eq!(std::fs::read(&parked_index).unwrap(), index_before);
        assert!(
            !root.join(IMAGES_DIR).join("4.png").exists(),
            "失败必须清理新原图"
        );
        assert!(
            !root.join(THUMBS_DIR).join("4.png").exists(),
            "失败必须清理新缩略图"
        );
        assert!(
            temp_files_in(&root).is_empty(),
            "rename 失败后必须清理本次自己的唯一临时文件"
        );

        std::fs::remove_dir(root.join(INDEX_FILE)).unwrap();
        std::fs::rename(&parked_index, root.join(INDEX_FILE)).unwrap();
        let entry = store
            .add(insert(
                &frame(72, 56, 200),
                2,
                240,
                1_700_000_002,
                "2026-09-29 20:00:02",
            ))
            .unwrap();
        assert_eq!(entry.id, 4, "失败的那次不得耗尽/污染 id");
        let ids: Vec<u64> = store.entries().iter().map(|item| item.id).collect();
        assert_eq!(ids, vec![4, 3]);
        assert!(!root.join(IMAGES_DIR).join("1.png").exists());
        assert!(!root.join(IMAGES_DIR).join("2.png").exists());
        assert!(root.join(IMAGES_DIR).join("4.png").is_file());
        assert_eq!(
            HistoryStore::open(&root)
                .entries()
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            vec![4, 3]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn apply_limit_prunes_entries_files_and_persists_ordering() {
        let root = temp_root("apply-limit");
        let mut store = HistoryStore::open(&root);
        for i in 0..5 {
            add(&mut store, 64, 48, i * 10, 10);
        }
        store.apply_limit(2).unwrap();
        assert_eq!(
            store
                .entries()
                .iter()
                .map(|entry| entry.id)
                .collect::<Vec<_>>(),
            vec![5, 4]
        );
        for evicted in 1..=3 {
            assert!(
                !root
                    .join(IMAGES_DIR)
                    .join(format!("{evicted}.png"))
                    .exists()
            );
            assert!(
                !root
                    .join(THUMBS_DIR)
                    .join(format!("{evicted}.png"))
                    .exists()
            );
        }
        for kept in 4..=5 {
            assert!(root.join(IMAGES_DIR).join(format!("{kept}.png")).is_file());
            assert!(root.join(THUMBS_DIR).join(format!("{kept}.png")).is_file());
        }
        let reopened = HistoryStore::open(&root);
        assert_eq!(
            reopened
                .entries()
                .iter()
                .map(|entry| entry.id)
                .collect::<Vec<_>>(),
            vec![5, 4],
            "重新打开后限额清理结果必须仍在"
        );

        // 与 add 同为事务式：清单保存失败时不能先删文件/先改内存。
        let parked_index = root.join("index.toml.parked-before-failure");
        std::fs::rename(root.join(INDEX_FILE), &parked_index).unwrap();
        let index_before = std::fs::read(&parked_index).unwrap();
        std::fs::create_dir(root.join(INDEX_FILE)).unwrap();
        let before_entries = store.entries().to_vec();
        assert!(store.apply_limit(1).is_err());
        assert_eq!(store.entries(), before_entries.as_slice());
        assert!(root.join(IMAGES_DIR).join("4.png").is_file());
        assert!(root.join(THUMBS_DIR).join("4.png").is_file());
        assert_eq!(std::fs::read(&parked_index).unwrap(), index_before);
        assert!(temp_files_in(&root).is_empty());

        std::fs::remove_dir(root.join(INDEX_FILE)).unwrap();
        std::fs::rename(&parked_index, root.join(INDEX_FILE)).unwrap();
        store.apply_limit(1).unwrap();
        assert_eq!(
            store
                .entries()
                .iter()
                .map(|entry| entry.id)
                .collect::<Vec<_>>(),
            vec![5]
        );
        assert!(!root.join(IMAGES_DIR).join("4.png").exists());
        store.apply_limit(0).unwrap();
        assert!(store.is_empty());
        assert!(!root.join(IMAGES_DIR).join("5.png").exists());
        assert!(HistoryStore::open(&root).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn repeated_corrupt_indexes_keep_distinct_backups() {
        let root = temp_root("repeat-corrupt-backups");
        std::fs::create_dir_all(&root).unwrap();
        let first = b"version = 1\nentries = [ first broken index".to_vec();
        std::fs::write(root.join(INDEX_FILE), &first).unwrap();
        let first_store = HistoryStore::open(&root);
        assert!(first_store.is_empty() && !first_store.is_read_only());

        let second = b"version = 1\nentries = [ second broken index".to_vec();
        std::fs::write(root.join(INDEX_FILE), &second).unwrap();
        let second_store = HistoryStore::open(&root);
        assert!(second_store.is_empty() && !second_store.is_read_only());

        let backups: Vec<PathBuf> = std::fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("index.toml.broken-"))
            })
            .collect();
        assert_eq!(
            backups.len(),
            2,
            "连续两次损坏必须留下两份不同备份：{backups:?}"
        );
        let kept: Vec<Vec<u8>> = backups
            .iter()
            .map(|path| std::fs::read(path).unwrap())
            .collect();
        assert!(kept.contains(&first), "第一份损坏清单被后续备份覆盖");
        assert!(kept.contains(&second), "第二份损坏清单没有完整保留");
        assert!(!root.join(INDEX_FILE).exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn concurrent_atomic_writes_to_same_path_keep_one_whole_payload_and_no_temp_files() {
        use std::sync::{Arc, Barrier};

        const WRITERS: usize = 8;
        const ROUNDS: usize = 12;
        let root = temp_root("atomic-concurrent");
        std::fs::create_dir_all(&root).unwrap();
        let target = root.join(INDEX_FILE);
        let barrier = Arc::new(Barrier::new(WRITERS));

        let payloads: Vec<Vec<u8>> = (0..WRITERS)
            .map(|writer| format!("writer-{writer}:{}", "z".repeat(writer * 173 + 1)).into_bytes())
            .collect();
        let mut handles = Vec::new();
        for payload in &payloads {
            let payload = payload.clone();
            let target = target.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(std::thread::spawn(
                move || -> std::result::Result<(), String> {
                    barrier.wait();
                    for round in 0..ROUNDS {
                        write_atomically(&target, &payload)
                            .map_err(|err| format!("round {round}: {err}"))?;
                    }
                    Ok(())
                },
            ));
        }
        for handle in handles {
            handle
                .join()
                .expect("并发原子写线程不应 panic")
                .expect("并发原子写同一路径不应失败");
        }

        let final_bytes = std::fs::read(&target).unwrap();
        assert!(
            payloads.iter().any(|payload| payload == &final_bytes),
            "最终内容必须是某一个写者的完整字节串，不能混写"
        );
        assert!(
            temp_files_in(&root).is_empty(),
            "成功后不应残留唯一临时文件：{:?}",
            temp_files_in(&root)
        );
        let names: Vec<String> = std::fs::read_dir(&root)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![INDEX_FILE.to_owned()]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
