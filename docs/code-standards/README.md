# 企业级代码开发规范（多语言）

一套**可直接落地执行**的工程规范，覆盖 Java / Go / Rust / React / Vue（含 TypeScript），
并把「魔法值、常量定义、关键节点日志、代码规整化」这四个跨语言顽疾单独抽成通用专题。

设计目标有三个：

1. **给人看**：可作为 Code Review 清单、新人上手材料、团队约定的唯一出处。
2. **给 AI 用**：结构化的规则编号与硬约束，便于作为 prompt / context 注入，减少 AI 自由发挥。
3. **可裁剪**：语言文档彼此独立，共用同一套骨架；一个项目只需带对应语言 + 通用专题。

---

## 一、文档地图

| 文件 | 内容 | 适用对象 |
|---|---|---|
| [00-通用规范.md](00-通用规范.md) | 与语言无关的工程公理：错误处理、并发、配置、安全、测试、提交、依赖治理 | 所有项目 |
| [01-Java开发规范.md](01-Java开发规范.md) | Java + Spring Boot 生态：命名、异常、并发、事务、MyBatis、日志、测试 | Java 服务端 |
| [02-Go开发规范.md](02-Go开发规范.md) | Go 工程化：包设计、错误包装、context、goroutine、接口、测试、工具链 | Go 服务端 |
| [03-Rust开发规范.md](03-Rust开发规范.md) | Rust 惯用法：所有权、错误分层、async、unsafe 政策、API 设计、Clippy | Rust 服务/工具 |
| [04-React开发规范.md](04-React开发规范.md) | React + TS 前端：类型、Hooks、状态分层、数据请求、性能、可访问性、测试 | React 前端 |
| [05-Vue开发规范.md](05-Vue开发规范.md) | Vue 3 + TS 前端：SFC、响应式、组件通信、Pinia、路由、性能、测试 | Vue 前端 |
| [06-日志规范.md](06-日志规范.md) | 结构化日志、级别语义、字段字典、关键节点矩阵、脱敏、采样 | 所有项目 |
| [07-常量与配置规范.md](07-常量与配置规范.md) | 魔法值判定、常量分层、枚举、配置外置、密钥管理、存量治理 | 所有项目 |
| [AGENTS.md](AGENTS.md) | 给 AI 编码助手的硬约束速查（可复制到仓库根目录） | AI / 工具链 |

> 建议阅读顺序：先 00 → 07 → 06，再读语言篇。语言篇会引用 00/06/07 的约定，但不重复展开。

---

## 二、规则体系

### 2.1 级别

| 级别 | 含义 | 违反后果 |
|---|---|---|
| **【强制】** | 安全、正确性、可维护性底线 | 阻断合并（CI 或 Review 必须拦截） |
| **【推荐】** | 公认最佳实践，特殊情况可偏离 | Review 需说明理由 |
| **【参考】** | 风格偏好与团队可选约定 | 不阻断 |

### 2.2 编号

格式：`<语言/域>-<类别>-<两位序号>`，例如 `JAVA-CONC-07`、`REACT-STATE-03`。

| 域前缀 | 含义 |
|---|---|
| `GEN-` | 通用规范 |
| `JAVA-` / `GO-` / `RUST-` / `REACT-` / `VUE-` | 各语言规范 |
| `LOG-` / `CONST-` | 日志、常量与配置专题 |

| 类别 | 覆盖内容 |
|---|---|
| `NAMING` | 命名 |
| `CONST` | 常量、魔法值、配置 |
| `STRUCT` | 分层、包/模块、依赖方向 |
| `TYPE` | 类型、错误处理、数据建模 |
| `CONC` | 并发、异步 |
| `STATE` | 前端状态与副作用 |
| `LOG` | 日志与可观测性 |
| `TEST` | 测试与质量门禁 |
| `SEC` / `PERF` | 安全、性能红线 |
| `FRAME` | 框架与工程实践 |
| `DOC` | 注释与文档 |

编号用于 Review 引用、例外登记与规则检索。新增规则顺延编号，不复用已删除编号；废弃规则标记 `[已废弃 → 替代编号]`，保留至少一个大版本。
专题文档（`06`、`07`）采用扁平编号 `LOG-01`、`CONST-01`，其速查章即编号权威来源。

### 2.3 例外流程（Rule-Exception）

确需偏离【强制】规则时，必须同时具备：

1. 在代码处以注释标注：规则编号 + 原因 + 风险 + 失效条件（或计划修复的 issue）。
2. 在 PR 描述中列出例外条目，由至少一名 Owner 批准。
3. 例外有失效期，到期未修复则视为技术债，进入下个迭代。

```java
// Rule-Exception: JAVA-31 该三方 SDK 仅接受 String 状态码，适配层内转换
// 风险：新增状态需同步维护映射；失效条件：SDK 升级至 2.x 后移除
```

---

## 三、怎么用

### 3.1 新项目

1. 把 `00` + 对应语言文档 + `06` + `07` 复制到仓库 `docs/standards/`（或作为 submodule）。
2. 把 [AGENTS.md](AGENTS.md) 复制到仓库根目录（必要时同时命名为 `CLAUDE.md` 或放入 `.cursor/rules/`）。
3. 在 CI 中落地第 4 节的工具门禁，把【强制】规则变成自动化检查。
4. 在 `CONTRIBUTING.md` 中链接本规范，PR 模板引用「提交前自检」章节。

### 3.2 存量项目

1. 先跑一遍工具（Checkstyle / golangci-lint / Clippy / ESLint），得到基线问题数。
2. **新增代码全量执行【强制】，存量代码按模块逐步收敛**——不要一次性全量格式化，避免污染 git history。
3. 用 `.git-blame-ignore-revs` 忽略纯格式化提交。
4. 每个迭代消化一个模块的技术债，在 issue 中跟踪。

### 3.3 给 AI 的提示词模板

```text
你是本仓库的编码助手。开始前先阅读：
- docs/standards/AGENTS.md（硬约束）
- docs/standards/00-通用规范.md
- docs/standards/02-Go开发规范.md（按实际语言替换）
- docs/standards/06-日志规范.md、07-常量与配置规范.md

要求：
1. 遵守【强制】规则；偏离需说明理由。
2. 不新增依赖、不修改无关文件、不臆造 API。
3. 新增业务字面量必须常量化；关键节点必须按 06 的字段打日志。
4. 改完运行 <格式化/lint/测试命令> 并贴出真实输出。
5. 按 AGENTS.md 第 7 节的格式汇报变更、验证与风险。
```

---

## 四、自动化门禁建议

| 语言 | 格式化 | 静态检查 | 测试 |
|---|---|---|---|
| Java | Spotless / google-java-format | Checkstyle、SpotBugs、PMD、Error Prone、p3c-pmd | JUnit 5 + AssertJ + Testcontainers |
| Go | gofmt / goimports | `go vet`、staticcheck、golangci-lint（含 `mnd`、`goconst`、`errcheck`、`govet`） | `go test -race` + testify + testcontainers-go |
| Rust | rustfmt | `clippy -D warnings`、cargo-deny、cargo-audit | `cargo test`、nextest、proptest |
| React/Vue | Prettier | ESLint（typescript-eslint、react-hooks / vue 官方插件）、`tsc --noEmit` | Vitest + Testing Library + MSW + Playwright |

**合并门禁（最低要求）**：格式化通过 → lint 0 error → 类型检查通过 → 单测通过 → 覆盖率不低于基线 → 无新增高危依赖漏洞。

---

## 五、冲突裁决

规范之间出现冲突时，按以下优先级判定：

1. **安全与正确性** > 一切风格约定。
2. **语言官方规范**（如 Go 官方 Effective Go、Rust API Guidelines、Vue 官方风格指南）> 本文档的风格细节。
3. **本文档的工程约束**（日志、常量、错误处理、测试）> 个人偏好与历史习惯。
4. **仓库既有约定**（`AGENTS.md`、`CONTRIBUTING.md`、既有代码风格）> 本文档的【参考】级建议。

无法裁决时，以「6 个月后接手的人能否在 5 分钟内看懂」为标准做选择。

---

## 六、参考标准

- 阿里巴巴《Java 开发手册》（泰山版/嵩山版）与 p3c 规则集
- Google Java Style Guide、Google TypeScript Style Guide
- Uber Go Style Guide、Effective Go、Go Code Review Comments
- Rust API Guidelines、The Rust Performance Book、Clippy lint 列表
- Airbnb JavaScript/React Style Guide、React 官方文档（react.dev）
- Vue 官方风格指南（优先级 A/B/C）、Vue Router / Pinia 官方文档
- OWASP ASVS、OWASP Top 10、CWE Top 25
- OpenTelemetry 语义约定（日志字段与 trace 关联）
- Conventional Commits 1.0.0、Semantic Versioning 2.0.0

---

## 七、维护

- **归属**：由架构组 / Tech Lead 维护，语言篇由各语言 Owner 负责。
- **节奏**：每季度评审一次；语言大版本升级、重大事故复盘后必须复审。
- **变更**：修改【强制】规则需走 RFC，说明影响面与迁移方案；纯补充【参考】可直接提 PR。
- **版本**：规范随仓库打 tag（如 `standards-v1.3.0`），项目在 README 中声明采用的版本。
- **度量**：跟踪 lint 告警数、例外条目数、Review 返工率，作为规范有效性的反馈。

> 规范的价值不在于写得多全，而在于**能被自动检查、能被 Review 引用、能被新人读懂**。
> 任何一条无法执行或无法验证的规则，都应改写或删除。
