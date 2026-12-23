# Rust 开发规范（企业级）

| 项 | 内容 |
|---|---|
| 版本 | v1.0 |
| 适用范围 | 全部 Rust 代码：服务端二进制、库 crate、CLI、WASM 模块、构建脚本；含 AI 编码助手（Cursor / Claude Code / DSH）产出或修改的代码 |
| 基线版本 | Rust 2021 edition 为最低要求，新项目用 2024 edition；MSRV（最低支持版本）必须在 Cargo.toml 声明并在 CI 验证 |
| 配套文档 | 《00-通用规范.md》（跨语言通用原则）、《06-日志规范.md》、《07-常量与配置规范.md》 |

规则标签：【强制】违反即阻断合并；【推荐】默认遵守，偏离需在 PR 描述中给出理由与代价；【参考】可选最佳实践。每条规则末尾的"判定"是评审时能一次看出的客观依据，不依赖主观偏好。

## 1. 范围与基线

**edition 策略。** 存量 crate 锁 `edition = "2021"`，新 crate 一律 `edition = "2024"`；2024 edition 把 `unsafe_op_in_unsafe_fn` 提为默认告警并保留 `gen` 关键字，迁移必须单独提 PR，不与业务改动混在一起。

**MSRV 策略。** MSRV 是被 CI 真实编译验证的承诺，不是注释里的说明。`rust-version` 只升不降；升 MSRV 对库是 minor 变更，对二进制必须写进 CHANGELOG。

**权威参考。** 冲突时以官方文档为准，本规范只做取舍与落地：[Rust API Guidelines](https://rust-lang.github.io/api-guidelines/)、[Rust Style Guide](https://doc.rust-lang.org/style-guide/)、[Clippy lint 索引](https://doc.rust-lang.org/clippy/)、[The Rust Programming Language 第 9 章（错误处理）](https://doc.rust-lang.org/book/ch09-00-error-handling.html)、[Rustonomicon（unsafe 与 UB）](https://doc.rust-lang.org/nomicon/)、[Asynchronous Programming in Rust](https://rust-lang.github.io/async-book/)、[RFC 430（命名约定）](https://rust-lang.github.io/rfcs/0430-finalizing-naming-conventions.html)。

| 工具 | 职责 | 门禁位置 |
|---|---|---|
| rustfmt | 格式唯一裁决者 | 合并前 `cargo fmt --all --check` |
| clippy | 语义级 lint | 合并前 `-D warnings` |
| cargo-audit | RUSTSEC 漏洞库比对 | 每日定时 + 合并前 |
| cargo-deny | advisories / bans / licenses / sources | 合并前 |
| Miri | 未定义行为检测 | 含 `unsafe` 的 crate 必跑 |
| cargo-nextest | 并行测试执行（可选） | 可选，单测规模大时收益明显 |

```toml
# rustfmt.toml —— 只写稳定项。group_imports 等未稳定项需要 nightly，
# 一旦启用就必须全员同版本，否则 CI 与本地 fmt 结果不一致。
edition = "2024"
max_width = 100
reorder_imports = true
use_field_init_shorthand = true
use_try_shorthand = true
```

```toml
# Cargo.toml —— lint 与 MSRV 都声明在仓库里，不依赖个人环境
[package]
name = "order-service"
edition = "2024"
rust-version = "1.xx"          # 写实际值；CI 用它拉工具链真实编译

[lints.rust]
unsafe_code = "warn"           # 需要 unsafe 的 crate 改 deny 并加模块白名单

[lints.clippy]
unwrap_used = "deny"
expect_used = "warn"
print_stdout = "deny"          # 日志走 tracing，不走 stdout 宏
await_holding_lock = "deny"
```

- **RUST-FRAME-01 【强制】仓库根提供 rustfmt.toml 与统一 lint 配置，禁止依赖个人 `~/.rustfmt.toml`。** 格式分歧会污染每个 diff、掩盖真实改动；判定：在干净检出上 `cargo fmt --all --check` 必须零输出。
- **RUST-FRAME-02 【强制】CI 至少包含 fmt / clippy / test / msrv 四个 job，任一失败即阻断合并。** 只写在文档里的门禁等于没有门禁；判定：四个 required check 全绿且无 `continue-on-error`。
- **RUST-FRAME-03 【强制】MSRV 用 `rust-version` 声明，并由 CI 用该版本工具链真实编译。** 只在 README 写"支持某版本"是最常见的假承诺；判定：存在读取 `rust-version` 的工具链 job 且执行 `cargo build --all-features`。
- **RUST-DOC-01 【强制】库 crate 根模块启用 `#![deny(missing_docs)]`，二进制至少 `#![warn(missing_docs)]`。** 公开 API 缺文档等于契约缺失；判定：新增 `pub` 项未写文档注释时编译失败。
- **RUST-DOC-04 【强制】`TODO` / `FIXME` 必须带负责人与 issue 链接，禁止裸 TODO。** 无主注释永不收敛；判定：`grep -nE "(TODO|FIXME)( |:)"` 命中无归属者即违反。

## 2. 命名规范

- **RUST-NAMING-01 【强制】大小写严格遵循 RFC 430，不接受"看起来更好"的变体。** 命名是全生态共享的接口，偏离会让调用方不断猜；判定：clippy 的 `non_snake_case` / `non_camel_case_types` 已覆盖大部分，人工只查缩写与 feature flag。

| 元素 | 规则 | ✅ | ❌ |
|---|---|---|---|
| crate / 模块 / 文件 | snake_case，单词写全 | `order_service.rs` | `OrderService.rs`、`svc.rs` |
| 函数 / 方法 / 局部变量 | snake_case | `parse_invoice` | `parseInvoice` |
| 类型 / trait / enum 变体 | CamelCase，缩写出当单词 | `HttpClient`、`UserId` | `HTTPClient`、`UserID` |
| 常量 / static | SCREAMING_SNAKE_CASE | `MAX_RETRY_COUNT` | `maxRetryCount` |
| 泛型参数 | 单大写字母或表意 CamelCase | `T`、`K`、`Item` | `t`、`itemType` |
| 生命周期 | 短小写 | `'a`、`'de` | `'A`、`'input_data` |
| 宏 | snake_case 加 `!` | `sql_query!` | `SqlQuery!` |
| feature flag | kebab-case | `rustls-tls` | `rustls_tls` |

- **RUST-NAMING-02 【强制】getter 不带 `get_` 前缀，方法名就是字段语义。** `get_` 是 Java/C# 习惯，在 Rust 里会与 `HashMap::get` 这类可失败查找混淆；判定：`grep -n "fn get_"` 命中即改名，唯一例外是语义确为按键查找。
- **RUST-NAMING-03 【强制】转换方法区分 `as_` / `to_` / `into_` 的成本与所有权语义。** 名字是调用方判断"有无分配、是否转移所有权"的唯一线索；判定：`as_` 返回引用（零成本），`to_` 返回新值且有可见成本，`into_` 消耗 `self`，三者混用即违反。
- **RUST-NAMING-04 【强制】布尔方法用 `is_` / `has_` / `can_` 前缀。** 谓词命名让 `if x.is_empty()` 读起来是判断而非取值；判定：出现 `fn valid()`、`fn empty()` 这类返回 `bool` 的方法即违反。
- **RUST-NAMING-05 【参考】迭代器与容器方法沿用标准库词汇：`iter` / `iter_mut` / `into_iter` / `len` / `is_empty` / `get`。** 违反直觉的名字会逼调用方翻源码。
- **RUST-NAMING-06 【强制】禁止拼音、无共识缩写与类型前缀（匈牙利命名）。** 编码信息已在类型系统里，重复写在名字上只会误导；判定：`str_name`、`yh_id`、`user_list: Vec<User>` 一律打回。
- **RUST-NAMING-08 【强制】转换 trait 的命名与语义必须匹配 C-CONV-TRAITS：无损用 `From`，可失败用 `TryFrom`。** 名实不符会让 `?` 传播链断裂；判定：自造 `to_domain()` 做无损转换即违反。

```rust
pub struct Temperature(f64);

impl Temperature {
    // ✅ 借用 → 借用：零成本，不改变所有权
    pub fn as_celsius(&self) -> f64 { self.0 }

    // ✅ 借用 → 新值：有计算成本，但 self 仍可用
    pub fn to_fahrenheit(&self) -> Temperature { Temperature(self.0 * 9.0 / 5.0 + 32.0) }

    // ✅ 消耗 self：转换后原值不可再用，可复用其内部资源
    pub fn into_kelvin(self) -> Temperature { Temperature(self.0 + 273.15) }
}

// ❌ 用 to_ 返回借用：调用方会以为有分配，且容易误当拷贝语义
// pub fn to_label(&self) -> &str { &self.label }
```

## 3. 常量、魔法值与配置

- **RUST-CONST-01 【强制】编译期已知且不可变的量用 `const`；需要唯一地址或被取址时用 `static`。** `const` 会在每个使用点内联复制，`static` 才有稳定地址；判定：对 `const` 取引用或期望全局唯一实例即违反。
- **RUST-CONST-02 【强制】禁止裸数字：超时、重试、容量、端口、阈值必须是有名常量。** 常见但错误的是把 `Duration::from_millis(2000)` 直接内联——评审无法判断单位与来源，改一处要全文搜；判定：该类字面量命中即需提取。
- **RUST-CONST-03 【推荐】运行期初始化的全局只读值用 `std::sync::LazyLock`，一次性可失败初始化用 `OnceLock`。** 二者是标准库设施，无需引入 `lazy_static` / `once_cell`。
- **RUST-CONST-04 【强制】魔法字符串用 `enum` 或 newtype 表达，不用散落的 `&str` 比较。** 字符串比较把错误从编译期推迟到运行期；判定：`if status == "paid"` 这类字面量比较命中即违反。
- **RUST-CONST-05 【推荐】带物理单位的量把单位写进标识符（`_MS` / `_BYTES` / `_SECS`）。** 单位混用是线上事故的常见来源。
- **RUST-CONST-06 【强制】端点、密钥、租户 ID 等环境相关值只能来自配置或环境变量，不得写成 `const`。** 写死的值必然在换环境时被手工改动；判定：源码出现 `https://` 字面量或 `const` 凭证即违反。
- **RUST-CONST-08 【强制】禁止 `bool` 位置参数，二态行为也用 `enum`。** 常见但错误的是 `f(true, false)`——调用点完全不可读，且加第三个状态时必然破坏签名；判定：签名出现无名字 `bool` 参数即违反。

```rust
use std::sync::{LazyLock, OnceLock};
use std::time::Duration;

pub struct ClientConfig { pub timeout: Duration, pub retries: u32 }

// ✅ 编译期常量：零运行时成本、可内联、改一处即可
pub const MAX_RETRY_COUNT: u32 = 3;
pub const CONNECT_TIMEOUT_MS: u64 = 2_000; // 单位进名字，避免"2000 是毫秒还是秒"

// ✅ 启动后不再变化的全局只读配置
pub static DEFAULTS: LazyLock<ClientConfig> = LazyLock::new(|| ClientConfig {
    timeout: Duration::from_millis(CONNECT_TIMEOUT_MS),
    retries: MAX_RETRY_COUNT,
});

// ✅ 一次性初始化：重复初始化返回 Err，天然防止被覆盖
pub static RUNTIME_STATE: OnceLock<u32> = OnceLock::new();

// ❌ 裸数字：单位与来源都不可见
// let timeout = Duration::from_millis(2000);
// ❌ 环境相关值写成常量：换环境必须改代码重新发版
// const API_BASE: &str = "https://staging.internal.example.com";
```

魔法值深水区（分级、集中管理、环境覆盖优先级）详见《07-常量与配置规范.md》。

## 4. 代码组织与结构

- **RUST-STRUCT-01 【强制】workspace 按依赖方向分层，箭头单向：`domain` ← `app` ← `adapter` ← `bin`。** 反向依赖会让领域层被迫知道 HTTP 与数据库，测试随之变重；判定：`cargo tree -i axum` 显示 `domain` 依赖即违反。
- **RUST-STRUCT-02 【强制】可见性默认私有，跨模块共享优先 `pub(crate)`，`pub` 是经过确认的对外承诺。** `pub` 一旦发布就无法收回，属于 semver 约束；判定：diff 中新增 `pub fn` / `pub struct` 必须有文档注释与调用方。
- **RUST-STRUCT-03 【强制】模块按职责切分，禁止 `utils.rs` / `common.rs` / `helpers.rs` 这类无主题容器。** 无主题模块会持续吸积无关代码，最终无人敢删；判定：文件名命中即需说明主题或拆分。
- **RUST-STRUCT-04 【强制】`bin` crate 只做装配（读配置、建连接池、起路由、等信号），业务逻辑放在可测的库 crate。** 二进制入口无法被集成测试直接调用；判定：`main.rs` 出现业务分支或 SQL 即违反。
- **RUST-STRUCT-05 【强制】feature flag 必须可加（additive），不得用互斥 feature 切换实现。** 两个下游依赖不同 feature 时，互斥会产生无法编译的并集；判定：`compile_error!` 用于"二选一"即违反。
- **RUST-STRUCT-06 【参考】公开 API 在 `lib.rs` 用 `pub use` 收敛，内部实现模块保持私有。** 收敛后重构路径不影响下游，重导出也便于统一加文档。
- **RUST-STRUCT-07 【强制】公开 enum / struct 增加字段或变体时用 `#[non_exhaustive]`（或字段私有）。** 否则每次扩展都是破坏性变更；判定：公开枚举无该属性即需说明为何永不扩展。
- **RUST-STRUCT-08 【推荐】规模阈值：函数 ≤ 50 行、参数 ≤ 4 个、嵌套 ≤ 3 层、文件 ≤ 400 行；超阈值时把参数收进配置结构体。** 阈值是触发重构讨论的信号而非硬指标；判定：clippy `too_many_arguments` 告警即需处理。

```rust
// src/order/mod.rs —— 对外只暴露端口与错误类型
mod repository; // ✅ 私有：外部不可见，可自由重构
mod service;
mod error;

pub use error::OrderError;
pub use service::{OrderService, SubmitOrder};

// ✅ 同 crate 跨模块复用，但不进入公开 API（不受 semver 约束）
pub(crate) fn normalize_id(raw: &str) -> String {
    raw.trim().to_ascii_lowercase()
}

// ❌ 全 pub：任何内部重构都变成下游的破坏性变更
// pub fn normalize_id(raw: &str) -> String
```

## 5. 类型系统与错误处理

**错误模型分两层：** 库 crate 用 `thiserror` 定义领域错误枚举，调用方能 `match`；应用/二进制用 `anyhow` 统一出口，避免为每个上层函数造错误类型。语义见 [The Rust Programming Language 第 9 章](https://doc.rust-lang.org/book/ch09-00-error-handling.html)。

- **RUST-TYPE-01 【强制】用 newtype 表达领域语义（`OrderId`、`Money`、`Email`），不用裸 `String` / `u64` 承载业务含义。** 常见但错误的是用 `String` 当类型——参数可互换且编译器不报错；类型系统是唯一免费的编译期校验。
- **RUST-TYPE-02 【强制】库 crate 用 `thiserror` 定义枚举错误；应用/二进制用 `anyhow`。** `Box<dyn Error>` 会抹掉可 `match` 的变体；判定：库的公共 API 返回 `anyhow::Result` 或 `Box<dyn Error>` 即违反。
- **RUST-TYPE-03 【强制】库代码禁止 `unwrap()`；`expect()` 仅用于可证明的不变量且必须写明原因。** 常见但错误的是"反正不会 panic"——panic 把可恢复错误变成进程级故障；判定：`grep -n "\.unwrap()" src/` 命中即改，`expect("failed")` 等同违反。
- **RUST-TYPE-04 【强制】禁止吞错：`let _ =` 丢弃 `Result`、`if let Ok(_)` 静默跳过都要处理或记录。** 吞错让故障表现为"功能偶发不生效"，排查成本极高；判定：确需忽略时必须紧跟注释说明为何失败可接受。
- **RUST-TYPE-05 【强制】错误链必须保留 `source`；`Display` 面向使用者，不泄漏内部实现。** 断链后只能看到最外层文案，定位不到根因；判定：变体既无 `#[from]` / `#[source]` / `#[error(transparent)]`，上层也未手工接 `source` 即违反。
- **RUST-TYPE-06 【强制】应用层用 `anyhow::Context` 补充"在做什么"，不只传"发生了什么"。** 同一 `io::Error` 在十个调用点有十种含义；判定：`?` 直接作用于 `io` / `parse` 结果且无 `.context(...)` 即违反。
- **RUST-TYPE-07 【强制】只读文本参数用 `&str`，不用 `&String`；需要拥有时才收 `String`。** `&String` 会拒绝 `&'static str` 与切片；判定：clippy `ptr_arg` 告警即违反。
- **RUST-TYPE-14 【强制】禁止为绕过借用检查器而 `clone()`；跨线程 `'static` 传递、小对象拷贝属合理用法。** 常见但错误的是"先 clone 让它编译通过"——热路径深拷贝会让性能随数据量塌陷；判定见下表。
- **RUST-TYPE-08 【推荐】`Cow<'_, str>` 只用于"多数情况借用、少数情况需要拥有"的分支。** 无条件用 `Cow` 会让签名变复杂却仍在分配。
- **RUST-TYPE-09 【强制】`Display` 与 `Debug` 职责分离：`Display` 给最终用户，`Debug` 给开发者诊断。** 混用会让日志里出现面向用户的文案、排障时缺字段；判定：`impl Display` 输出结构体全部字段即违反。
- **RUST-TYPE-10 【推荐】泛型与 `dyn Trait` 的取舍：热路径、编译期已知类型用泛型；异构集合、需减小单态化体积用 `Box<dyn Trait>`。** 泛型换来零成本与内联，代价是编译时间与代码膨胀。
- **RUST-TYPE-11 【推荐】用 sealed trait 限制外部实现，把"可扩展"变成显式设计决定。** 公开 trait 的每个方法都是永久承诺，外部实现会锁死演进空间。
- **RUST-TYPE-12 【强制】参数位 `impl Trait` 等价于泛型，返回位 `impl Trait` 隐藏具体类型；不得用它掩盖应显式命名的类型。** 判定：返回 `impl Iterator` 前先确认调用方不需要该迭代器的额外能力。
- **RUST-TYPE-13 【推荐】避免过度泛型：一个类型参数只为"未来可能复用"而存在时应删掉。** 泛型会把错误信息从"类型不对"变成一屏约束推导。

**`clone` 的判定标准**（Rust 没有隐式拷贝）：

| 场景 | 判定 | 依据 |
|---|---|---|
| 跨线程传递（`tokio::spawn` 要求 `'static`） | 允许 | 所有权必须转移，无替代方案 |
| 小对象、短生命周期（`Arc`、短 `String`） | 允许 | 拷贝成本低于借用带来的复杂度 |
| 同函数内为绕开借用检查器 | 禁止 | 是设计问题：重排计算顺序或拆分函数 |
| 大结构在热路径 / 循环内 | 禁止 | 改用 `&T`、`Cow`、`Arc<T>` |
| 数据需跨 `await` 持有 | 优先 `Arc` | 引用计数 O(1)，深拷贝是 O(n) |

```rust
use thiserror::Error;

#[derive(Debug, Error)]
pub enum OrderError {
    // ✅ 变体自带上下文，调用方可 match，也可直接展示
    #[error("order {id} not found")]
    NotFound { id: String },

    #[error("invalid quantity: {0}")]
    InvalidQuantity(u32),

    // ✅ 保留 source：错误链完整，Display 不泄漏底层实现
    #[error("storage unavailable")]
    Storage(#[source] sqlx::Error),

    // ✅ transparent + from：包装一行完成，且不丢失原始信息
    #[error(transparent)]
    Parse(#[from] std::num::ParseIntError),
}

// ❌ 把内部实现写进错误文案，等于把私有类型变成公共契约
// #[error("sqlx error: {0}")]
// Database(sqlx::Error),
```

```rust
use anyhow::Context;

// ✅ 应用层：Context 说明"在做什么"，source 链自动保留
pub fn load_config(path: &std::path::Path) -> anyhow::Result<ClientConfig> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("read config from {}", path.display()))?;
    toml::from_str(&raw)
        .with_context(|| format!("parse config from {}", path.display()))
}

// ❌ 吞错：上报失败被静默丢弃，线上表现是"数据缺失"而非报错
// let _ = self.metrics.flush();
```

```rust
// ✅ newtype：把"这是什么"编码进类型，编译期拒绝 ID 混用
pub struct OrderId(String);

impl OrderId {
    pub fn parse(raw: &str) -> Result<Self, IdError> {
        if raw.is_empty() || raw.len() > 64 { return Err(IdError::InvalidLength); }
        Ok(Self(raw.to_owned()))
    }
}

// ✅ 只读文本参数用 &str：能收 &String、&'static str、日志切片
pub fn parse_code(code: &str) -> Result<u32, IdError> {
    u32::try_from(code.len()).map_err(|_| IdError::InvalidLength)
}

// ❌ &String 参数：调用方被逼写 &s.to_string() 或多一次 clone
// pub fn parse_code(code: &String) -> Result<u32, IdError>
```

**`Rc<RefCell<>>` 与自引用结构。** `Rc<RefCell<T>>` 不是 `Send`，`borrow_mut` 冲突会在运行期 panic，等于把借用检查器换成运行时崩溃；共享可变状态优先"单所有者 + 消息传递"或 `Arc<Mutex<T>>`。自引用结构（解析后指向自身缓冲）不要手写 `unsafe` 自指针，用 `Pin` 封装或 `self_cell` / `ouroboros` 这类成熟 crate。

## 6. 并发与异步

- **RUST-CONC-01 【强制】跨线程共享的类型必须满足 `Send` / `Sync`，这是编译期契约。** 用 `Rc`、裸 `Cell` 做共享会在 `spawn` 处编译失败——不是障碍，是设计反馈；判定：为让它编译而加 `unsafe impl Send` 即违反。
- **RUST-CONC-02 【强制】共享状态选型必须写清理由：`Arc<Mutex>` / `Arc<RwLock>` / 通道三选一，并在 PR 说明。** 选错会带来阻塞 runtime 或写者饥饿，二者都只在压测时暴露。

| 需求 | 选型 | 代价 |
|---|---|---|
| 极短临界区、只改几个字段 | `Arc<std::sync::Mutex<T>>`，锁内不做 IO | 锁内阻塞会占住 worker 线程 |
| 读多写少、单次读较长 | `Arc<tokio::sync::RwLock<T>>` | 公平性与写者饥饿需实测 |
| 生产者-消费者、任务解耦 | `mpsc::channel(cap)`，有界 | 必须处理背压与关闭 |
| 广播 / 配置热更新 | `tokio::sync::broadcast` / `watch` | 慢订阅者会丢消息 |

- **RUST-CONC-03 【强制】`tokio::spawn` 的 future 必须 `'static + Send`，跨任务数据用 `Arc` 或显式 clone 转移所有权。** 借用无法跨任务存活，这是 runtime 的硬约束；判定：为跨任务借用而引入 `transmute` 或裸指针即违反。
- **RUST-CONC-04 【强制】任何可能阻塞的操作（同步 IO、CPU 密集、加解密、大文本正则）必须放进 `spawn_blocking`。** 常见但错误的是在 handler 里直接 `std::fs::read`——阻塞 worker 线程会让整机吞吐塌陷；判定：`async fn` 内出现 `std::fs::`、`std::thread::sleep` 且无 `spawn_blocking` 即违反。
- **RUST-CONC-05 【强制】`select!` 的每个分支必须确认取消安全。** 分支被 drop 时未完成的操作不会回滚：`sleep` / `recv` / `read` 取消安全，`read_exact` / `write_all` 不安全（缓冲区可能已部分读写）；需要原子语义时放进独立任务用 `oneshot` 等待。
- **RUST-CONC-06 【强制】禁止让 `std::sync::MutexGuard` 跨 `await` 存活。** 守卫不满足 `Send`，持锁等待会让其他任务死锁；判定：clippy `await_holding_lock` 告警即违反。
- **RUST-CONC-07 【强制】任务间队列一律有界，容量必须是有名常量。** 无界队列把内存压力转成 OOM 并丢掉背压信号；判定：`mpsc::unbounded_channel` 出现即需说明。
- **RUST-CONC-08 【强制】`spawn` 必须有归属：用 `JoinHandle` 收敛、`JoinSet` 批量管理，并设置超时。** 游离任务在关停时无人等待，优雅退出形同虚设。
- **RUST-CONC-09 【推荐】共享状态最小化：优先"消息传递 + 单所有者"，只在确实需要并发读写时上锁。** 锁的复杂度随调用点数量增长。

```rust
use tokio::sync::mpsc;

// ✅ 有界通道 + 单 worker：共享状态只存在于 worker 内部，无需加锁
let (tx, mut rx) = mpsc::channel::<Command>(256); // 有界 = 背压，不是无限缓冲
tokio::spawn(async move {
    while let Some(cmd) = rx.recv().await { // recv 取消安全，可放进 select!
        handle(cmd).await;
    }
});
tx.send(Command::Flush).await?; // 队列满时在此 await，天然限流

// ✅ CPU 密集任务移出 async 线程；expect 写明为何不可能失败
let digest = tokio::task::spawn_blocking(move || expensive_hash(&payload))
    .await
    .expect("spawn_blocking 仅在 runtime 关闭时失败");

// ❌ 在 async 任务里直接做同步 IO，占住 worker 线程
// let body = std::fs::read(path)?;
```

## 7. 日志与可观测性

本章只写 Rust 侧落地方式。级别语义、字段字典与 `trace_id` 传播规则详见《06-日志规范.md》。

- **RUST-LOG-01 【强制】统一使用 `tracing`，禁止 `println!` / `eprintln!` / `log` 宏。** 常见但错误的是用 `println!` 打关键路径——只有 `tracing` 能同时表达结构化字段与异步调用链的 span 嵌套；判定：clippy `print_stdout` / `print_stderr` 告警即违反。
- **RUST-LOG-02 【强制】函数入口用 `#[instrument]` 生成 span，并 `skip` 掉大对象与敏感参数。** 默认会把所有 `Debug` 参数写进日志，密码与请求体因此泄漏；判定：`#[instrument]` 未 skip 含凭证/大 body 的参数即违反。
- **RUST-LOG-03 【强制】日志字段必须结构化（`field = value`），禁止把变量拼进字符串。** 拼接后的文本无法检索与聚合，等于不可查询；判定：`info!("order {} failed: {}", id, err)` 命中即违反。
- **RUST-LOG-04 【强制】记录错误用 `error!(error = ?err)` 或 `?err`，保留 source 链。** `{}` 只打印最外层文案，根因丢失；判定：含 `source` 的错误类型以 `{}` 打印即违反。
- **RUST-LOG-05 【强制】库 crate 不得初始化全局 subscriber，只发事件。** 库自己装 subscriber 会与宿主冲突（重复输出、级别被覆盖）；判定：库的 `lib.rs` 出现 `tracing_subscriber::` 即违反。
- **RUST-LOG-06 【推荐】高频路径的 `debug!` 用 `if tracing::enabled!(Level::DEBUG)` 保护昂贵字段构造。** 未启用时仍会构造参数，热路径上是纯开销。

| 设施 | Rust 侧职责 | 反例 |
|---|---|---|
| `span` | 表达"一次请求/一次任务"的边界，跨 `await` 自动携带 | 用日志文本手工拼请求 ID |
| `field` | 结构化键值，供检索与聚合 | 把 `format!` 结果塞进 message |
| `subscriber` | 只在 `main` 或测试初始化一次 | 每个模块各建一个 subscriber |

```rust
use tracing::{error, info, instrument};

#[instrument(
    skip(db, payload),                                 // ✅ 大对象不进 span
    fields(order_id = %id, tenant = %ctx.tenant_id, bytes = payload.len())
)]
pub async fn submit(db: &Db, id: OrderId, payload: &[u8]) -> Result<(), SubmitError> {
    // ✅ 结构化字段：可被检索、聚合，无需正则解析
    info!(attempt = 1, "submit started");

    let res = db.insert(&id, payload).await;
    if let Err(err) = &res {
        // ✅ ?err 打印 source 链；{} 只打印最外层文案
        error!(error = ?err, "submit failed");
    }
    res
}

// ❌ 字符串拼接 + 默认全量参数：不可检索，且会泄漏入参
// #[instrument]
// info!("submit failed for {} with {}", id, payload.len());
```

## 8. 测试与质量门禁

- **RUST-TEST-01 【强制】单元测试放同文件 `#[cfg(test)] mod tests`，集成测试放 `tests/` 且只走公共 API。** 同文件测试能访问私有项，集成测试才能验证真实契约；判定：`tests/` 下出现 `crate::` 内部路径即违反。
- **RUST-TEST-02 【强制】测试禁止依赖执行顺序与共享可变全局状态。** 并行执行下顺序不确定，偶发失败会耗尽团队对 CI 的信任；判定：测试间靠 `static mut`、同一文件路径或环境变量互相传值即违反。
- **RUST-TEST-03 【强制】`#[should_panic]` 必须带 `expected` 片段。** 否则任何 panic（包括测试自身的 `unwrap`）都会让测试误通过；判定：出现裸 `#[should_panic]` 即违反。
- **RUST-TEST-04 【强制】断言必须具体：禁止只写 `assert!(result.is_ok())`。** 只断言"成功"无法发现成功但结果错误；判定：断言未检查返回值内容或错误变体即违反。
- **RUST-TEST-05 【推荐】不变量、编解码、解析器用 `proptest` 做属性测试。** 手写样例覆盖不到边界组合，属性测试能自动收缩出最小反例。
- **RUST-TEST-06 【推荐】性能用 `criterion` 基准，独立 job 运行，不阻塞常规合并。** 基准受机器噪声影响，阻塞合并会产生假失败。
- **RUST-TEST-07 【推荐】文档示例即可编译的 doc test；确需跳过时用 `no_run` 或 `ignore` 并说明原因。** 文档里的代码腐烂最快，doc test 是唯一防腐手段。

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn rejects_empty_code() {
        let err = parse_code("").unwrap_err();
        // ✅ 断言具体变体，而非"确实失败了"
        assert!(matches!(err, IdError::InvalidLength));
    }

    #[test]
    #[should_panic(expected = "quantity must be positive")]
    fn validate_panics_on_zero() { validate_quantity(0); }

    proptest! {
        // ✅ 属性断言：编码后再解码必须回到原值
        #[test]
        fn roundtrip(v in any::<i64>()) {
            prop_assert_eq!(decode(encode(v)).expect("codec must roundtrip"), v);
        }
    }
}
```

**clippy 的取舍策略。** CI 用 `-D warnings` 让默认组绝对干净；`pedantic` 全开会在 `must_use_candidate`、`module_name_repetitions` 这类风格项上产生大量噪声，正确做法是按 crate 挑选：公共库开 `missing_errors_doc`、`missing_panics_doc`，应用层只开与正确性相关的子集。任何 `#[allow]` 必须附原因，且优先用 `#[expect(...)]`——它在告警消失时会反过来提醒你删掉豁免。

## 9. 安全与性能红线

- **RUST-SEC-01 【强制】`unsafe` 默认禁止：不需要它的 crate 在根模块写 `#![forbid(unsafe_code)]`。** 编译期可验证的禁令比评审更可靠；判定：无该属性且无 PR 说明即违反。
- **RUST-SEC-02 【强制】每个 `unsafe` 块必须有 `// SAFETY:` 注释，逐条说明满足的不变量。** 注释是唯一审计入口，AI 生成的 `unsafe` 尤其需要人工核对前提；判定：clippy `undocumented_unsafe_blocks` 告警即违反。
- **RUST-SEC-03 【强制】`unsafe` 必须封装在安全抽象内，不把裸指针或未校验句柄暴露给调用方。** 安全抽象的边界就是 UB 的边界；判定：`pub fn` 签名出现裸指针参数即违反。
- **RUST-SEC-04 【强制】含 `unsafe` 的 crate 必须在 CI 跑 Miri（`cargo +nightly miri test`）。** 别名违规与越界在常规测试里往往不报错。
- **RUST-SEC-05 【强制】禁止用 `unsafe` 做未经基准证明的优化。** 未证明的热点优化只带来 UB 风险，性能收益接近零。
- **RUST-SEC-06 【强制】依赖必须过 `cargo-audit` 与 `cargo-deny`（含 license 白名单）。** 供应链风险与许可证合规不能靠人工记忆；判定：CI 无这两个 job 即违反。
- **RUST-SEC-07 【强制】密钥、令牌、密码不得出现在源码、`Debug` 输出与日志字段中。** 派生 `Debug` 会无条件打印字段，是最常见的泄漏方式；判定：含凭证的结构体直接 `#[derive(Debug)]` 且会进日志即违反。
- **RUST-SEC-08 【强制】外部输入的边界转换用 `TryFrom` 或校验型 newtype，禁止 `as` 截断。** `u64 as u32` 静默丢高位，是权限判断类漏洞的经典来源；判定：解析路径出现 `as u32` / `as i32` 即违反。
- **RUST-PERF-01 【强制】已知长度时预分配（`Vec::with_capacity`），禁止先 `collect` 到中间容器再遍历。** 中间容器是纯分配开销，迭代器本身已是零成本抽象；判定：`let v: Vec<_> = ...collect(); for x in &v` 连续出现即违反。
- **RUST-PERF-02 【强制】`Box<dyn Trait>` 只用在分发边界：vtable 间接跳转会阻止内联，热循环内使用代价显著。** 动态分发的收益是编译体积与灵活性，不是速度；判定：热循环内出现 `Box<dyn ...>` 即违反。
- **RUST-PERF-03 【强制】禁止滥用 `#[inline]`：同 crate 内 LLVM 已自行决定，跨 crate 泛型已天然可内联。** 无差别标注会拖慢编译并干扰优化器判断；判定：批量 `#[inline]` 属噪声，删掉。
- **RUST-PERF-04 【强制】整数运算必须显式选择溢出语义（`checked_` / `saturating_` / `wrapping_`），不依赖 release 回绕。** debug 构建 panic、release 静默回绕，是"本地正常线上错"的经典来源；判定：可能溢出的算术无显式语义即违反。
- **RUST-PERF-05 【强制】panic 策略显式声明：默认 `unwind`；设 `panic = "abort"` 的 crate 必须确认不用 `catch_unwind`。** 二进制体积与崩溃行为的取舍不能靠默认值碰运气。
- **RUST-PERF-06 【推荐】优化前先测量：`cargo bench`、`cargo flamegraph` 或 `tracing` 打点。** 没有基线的优化无法证明有效，也无法防止回退。

```rust
/// # Safety
/// 调用方必须保证 `idx < self.len()`；违反会导致越界读取（UB）。
pub unsafe fn get_unchecked(&self, idx: usize) -> &T {
    // SAFETY: 契约要求 idx < self.len()；仅在基准证明边界检查是热点时才保留此函数。
    unsafe { self.data.get_unchecked(idx) }
}

// ✅ 解码路径不依赖 unsafe：长度用切片模式校验，转换依赖不变量
pub fn read_u32_be(buf: &[u8]) -> Result<u32, DecodeError> {
    let bytes: [u8; 4] = buf
        .get(..4)
        .ok_or(DecodeError::UnexpectedEof)?
        .try_into()
        .expect("slice of len 4 always converts to [u8; 4]"); // ✅ 上一行已保证
    Ok(u32::from_be_bytes(bytes))
}

// ❌ 未证明的 unsafe 优化：省一次边界检查，换来 UB 风险
// let v = unsafe { *self.data.get_unchecked(i) };
```

## 10. 框架与工程实践

**API 契约遵守 Rust API Guidelines。** 以下是可直接评审的落地对照：

| 条目 | 要求 | 落地 / 判定 |
|---|---|---|
| C-COMMON-TRAITS | 公开类型按语义实现常用 trait | 新增 `pub struct` 逐项确认 `Debug`/`Clone`/`PartialEq`/`Eq`/`Hash`/`Default`，不能实现要说明 |
| C-DEBUG | 所有公开类型实现 `Debug` | clippy `missing_debug_implementations` |
| C-SEND-SYNC | 可跨线程使用的类型应满足 `Send + Sync` | `spawn` 处编译失败即信号；关键类型用 `static_assertions` 固化 |
| C-GOOD-ERR | 错误类型实现 `Error + Display`，含 `Send + Sync + 'static` | 库公共 API 不得返回 `Box<dyn Error>` |
| C-METADATA | 公开项必须有文档注释 | `#![deny(missing_docs)]` |
| C-CONV-TRAITS | 转换用标准 trait：无损 `From`、可失败 `TryFrom`、借用 `AsRef` | 自造 `to_domain()` 做无损转换即打回 |
| C-MUST-USE | 返回 `Result` 或带副作用的类型标 `#[must_use]` | 忽略返回值时编译器告警 |

- **RUST-FRAME-04 【强制】axum handler 统一返回 `Result<T, ApiError>`，`ApiError` 实现 `IntoResponse`，handler 内禁止手工 `match` 状态码。** 错误映射散落在每个 handler 里必然不一致；判定：handler 中出现 `StatusCode::` 字面量即违反。
- **RUST-FRAME-05 【强制】错误响应体是外部契约：字段与文案稳定，内部错误只给固定对外文案。** 泄漏 SQL 错误或堆栈既是安全问题，也让前端无法稳定判断。
- **RUST-FRAME-06 【强制】共享状态通过 `State<AppCtx>` 显式注入，禁止全局可变单例。** 显式注入让依赖在签名上可见，测试也能构造替身。
- **RUST-FRAME-07 【强制】路径参数用结构化 `Path<T>` 提取，模板语法按 axum 版本写（0.8 起为 `{id}`，旧写法 `:id` 不再生效）。** 语法错误表现为 404 而非编译错误，极难发现。
- **RUST-FRAME-08 【强制】超时、限流、追踪、CORS 全部放进 tower 中间件层，不写在 handler 里。** 中间件保证每个路由行为一致且可单独测试；判定：handler 内出现手工计时或限流逻辑即违反。
- **RUST-FRAME-09 【强制】配置在启动时加载并校验，失败即退出（fail fast）。** 配置错误越早暴露越便宜；判定：首次请求时才读配置即违反。
- **RUST-FRAME-10 【强制】优雅关停：`with_graceful_shutdown` + 信号监听，等待在飞请求完成。** 否则每次发布都产生一批被中断的请求。
- **RUST-FRAME-11 【强制】所有出站调用必须设超时；重试仅限幂等操作且有次数上限。** 无超时的外部依赖会把本地线程池一起拖死；判定：`reqwest` / `sqlx` 调用点无超时配置即违反。
- **RUST-DOC-02 【强制】公开函数的文档必须覆盖：做什么、何时失败、`# Panics` 与 `# Safety`（如适用）。** 调用方不该为了知道会不会 panic 去读实现。
- **RUST-DOC-03 【推荐】crate 级文档给一个最小可运行示例，并保持可被 doc test 编译。** 示例是唯一被读者当作"正确用法"的代码。

```rust
use axum::{extract::{Path, State}, http::StatusCode,
           response::{IntoResponse, Response}, Json};

pub enum ApiError { NotFound(String), Internal(anyhow::Error) }

// ✅ 错误集中转换：状态码与响应体在一处维护，handler 只写 ?
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code, msg) = match self {
            Self::NotFound(id) => (StatusCode::NOT_FOUND, "order_not_found", format!("order {id} 不存在")),
            // ✅ 内部细节只进日志；对外给稳定文案
            Self::Internal(err) => {
                tracing::error!(error = ?err, "unhandled error");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal", "服务暂时不可用".to_owned())
            }
        };
        // trace_id 由中间件注入，字段定义详见《06-日志规范.md》
        (status, Json(serde_json::json!({ "code": code, "message": msg }))).into_response()
    }
}
```

## 11. 反模式 Top 10

| 反模式 | 后果 | 正确做法 |
|---|---|---|
| `unwrap()` 地狱 | 可恢复错误变成进程崩溃，线上无线索 | `?` + `thiserror`/`anyhow`；`expect` 必带原因（RUST-TYPE-03） |
| `clone()` 一把梭绕借用检查 | 热路径 O(n) 拷贝，性能随数据量塌陷 | 重排计算顺序、用 `&T`/`Cow`/`Arc`（RUST-TYPE-14） |
| `Rc<RefCell<>>` 满天飞 | 非 `Send`，`borrow_mut` 冲突运行期 panic | 单所有者 + 通道，或 `Arc<Mutex<T>>`（RUST-CONC-02） |
| async 里跑阻塞代码 | worker 线程被占，整机延迟尖刺 | `spawn_blocking` 或独立线程池（RUST-CONC-04） |
| 用 `String` 当类型 | 参数互换不报错，校验散落各处 | newtype + `TryFrom`（RUST-TYPE-01、RUST-SEC-08） |
| 错误类型用 `String` | 调用方无法 `match`，错误链断裂 | `thiserror` 枚举 + `#[from]`（RUST-TYPE-02） |
| `bool` 位置参数 | `f(true, false)` 不可读，加状态即破签名 | 二态也用 `enum`（RUST-CONST-08） |
| 魔法值散落各文件 | 改一处要全文搜，单位靠猜 | 有名常量 + 单位后缀（RUST-CONST-02） |
| 为"未来复用"加泛型 | 错误信息变成一屏约束推导，编译变慢 | 具体类型优先，需要时再泛化（RUST-TYPE-13） |
| `#[inline]` + `unsafe` 微优化 | 编译变慢、UB 风险上升、收益接近零 | 先基准测量再决定（RUST-PERF-03、RUST-SEC-05） |

## 12. 提交前自检清单

**必须（违反即不能合并）**

- [ ] RUST-TYPE-03 `src/` 下无 `unwrap()`；每处 `expect()` 写明原因
- [ ] RUST-TYPE-04 无 `let _ =` 吞掉 `Result`；忽略处附理由注释
- [ ] RUST-TYPE-02 库公共 API 不返回 `anyhow::Result` 或 `Box<dyn Error>`
- [ ] RUST-TYPE-05 每个错误变体保留 `source`
- [ ] RUST-TYPE-01 领域标识与金额用 newtype，未用裸 `String`/`u64`
- [ ] RUST-TYPE-07 只读文本参数为 `&str`，无 `&String`
- [ ] RUST-CONST-02 无裸数字：超时/重试/容量/端口均为有名常量
- [ ] RUST-CONST-08 无 `bool` 位置参数，二态用 `enum`
- [ ] RUST-NAMING-03 `as_`/`to_`/`into_` 与成本、所有权语义一致
- [ ] RUST-STRUCT-02 新增 `pub` 项都有文档注释且确有外部调用方
- [ ] RUST-CONC-04 `async fn` 内无同步 IO 与 CPU 密集计算
- [ ] RUST-CONC-06 无 `std` 锁守卫跨 `await`
- [ ] RUST-LOG-01 无 `println!`/`eprintln!`/`log` 宏
- [ ] RUST-LOG-03 日志字段结构化，无字符串拼接
- [ ] RUST-SEC-01 不需要 `unsafe` 的 crate 已加 `#![forbid(unsafe_code)]`
- [ ] RUST-SEC-02 每处 `unsafe` 有 `// SAFETY:` 注释
- [ ] RUST-SEC-07 含凭证的类型未派生 `Debug`，或已手写脱敏实现
- [ ] RUST-TEST-03 无裸 `#[should_panic]`，均带 `expected`
- [ ] RUST-FRAME-01 `cargo fmt --all --check` 通过
- [ ] RUST-FRAME-02 `cargo clippy --all-targets --all-features -- -D warnings` 通过

**建议（偏离需在 PR 说明）**

- [ ] RUST-PERF-01 已知长度的集合已预分配，无中间 `collect`
- [ ] RUST-PERF-04 可能溢出的整数运算已显式选择 `checked_`/`saturating_`
- [ ] RUST-CONC-05 `select!` 各分支已确认取消安全
- [ ] RUST-CONC-08 所有 `spawn` 有归属且有超时
- [ ] RUST-TEST-05 解析器与编解码新增了 `proptest` 属性测试
- [ ] RUST-DOC-02 新增公开函数写明 `# Panics` 与失败条件
- [ ] RUST-STRUCT-08 函数 ≤ 50 行、参数 ≤ 4 个、嵌套 ≤ 3 层
- [ ] RUST-TYPE-09 `Display` 未输出全部内部字段，敏感值已脱敏

跨语言通用原则详见《00-通用规范.md》；魔法值分级与配置优先级详见《07-常量与配置规范.md》；日志级别语义与字段字典详见《06-日志规范.md》。
