# AGENTS.md — AI 编码助手硬性约束

> 把本文件放在仓库根目录（或 `CLAUDE.md` / `.cursor/rules` / `.github/copilot-instructions.md`），
> 让 AI 在写代码前先读它。完整规则见同目录 `00`–`07` 文档，本文件只保留**不可协商**的部分。

## 0. 工作协议

1. **先读后写**：改任何文件前，先读相关文件与调用方，禁止凭文件名臆测实现。
2. **最小改动**：只改与任务相关的代码；禁止顺手重命名、重排、格式化无关文件。
3. **不臆造 API**：不确定的库/方法/配置项，先查代码库或官方文档；查不到就说不确定，禁止编造。
4. **不加依赖**：未经确认不新增三方依赖；优先用标准库与仓库已有工具。
5. **不降级质量**：禁止用 `@ts-ignore`、`// nolint`、`unwrap()`、`catch {}` 等方式绕过检查。
6. **改完自检**：跑格式化、lint、类型检查、相关测试；贴出真实结果，禁止声称"应该能过"。
7. **报告风险**：改动涉及数据、权限、兼容性、性能时，明确说明影响与回滚方式。

## 1. 通用硬规则（违反即返工）

| # | 规则 |
|---|---|
| 1 | 禁止魔法值：业务字面量必须常量化、枚举化或配置化 |
| 2 | 时间必须带单位：`Duration` / `time.Second` / `_MS` 后缀 |
| 3 | 状态、类型、角色用枚举/受限类型，禁止裸 `int` / `String` |
| 4 | 错误必须处理、包装或显式忽略并说明原因，禁止静默吞掉 |
| 5 | 外部调用必须设超时；只重试幂等操作，且次数有上限 |
| 6 | 函数 ≤ 50 行、参数 ≤ 4 个、嵌套 ≤ 3 层，超出即拆 |
| 7 | 禁止布尔位置参数，用枚举或具名参数 |
| 8 | 公共 API 必须有文档注释；TODO 必须带负责人与 issue |
| 9 | 配置外置、启动校验；禁止散落读环境变量 |
| 10 | 密钥禁止进入代码、配置、日志、前端产物 |
| 11 | SQL 必须参数化；禁止拼接用户输入 |
| 12 | 输入必须在边界校验，禁止信任外部数据 |
| 13 | 日志结构化、字段化；禁止字符串拼接 |
| 14 | 关键节点必须有日志：入口、出口、外部调用、状态变更、失败 |
| 15 | `trace_id` 必须跨服务、跨线程、跨 MQ 透传 |
| 16 | 日志与响应禁止包含密码、令牌、完整证件号/卡号/手机号 |
| 17 | 并发必须有界、可取消、有退出路径；资源必须释放 |
| 18 | 禁止死代码：不用的代码、开关、依赖直接删除 |
| 19 | 测试必须断言业务结果，禁止只断言状态码或"没抛异常" |
| 20 | 提交信息用 Conventional Commits；一个 PR 只做一件事 |

## 2. 语言速查

### Java

- 禁止 `Executors.newFixedThreadPool` 等工厂方法；用 `ThreadPoolExecutor` + 有界队列 + 命名线程 + 拒绝策略。
- 禁止 `e.printStackTrace()`、`System.out`、空 `catch`；异常必须带 cause。
- 资源用 try-with-resources；`finally` 不写 `return`。
- `BigDecimal` 用字符串构造，除法必须给 scale 与 `RoundingMode`；金额禁止 `double`。
- 禁止用 `==` 比较包装类型；`equals`/`hashCode` 必须成对。
- 状态码禁止 `int` 字面量，用 `enum`（带 code 与 `of()`）。
- Spring 用构造器注入；`@Transactional` 注意自调用、非 public、异常类型不回滚。
- MyBatis 用 `#{}`，禁止 `${}` 拼接；禁止 `select *`。
- 日志用 SLF4J 占位符；MDC 放 `trace_id`，请求结束必须 `clear()`。

### Go

- 错误必须 `fmt.Errorf("...: %w", err)` 包装；用 `errors.Is/As` 判断。
- `context.Context` 必须是第一个参数；禁止存进 struct；请求链路禁止 `context.Background()`。
- 每个 goroutine 必须有退出路径；用 `errgroup` 管理；并发度有界。
- `defer` 禁止写在循环体内；`resp.Body` 必须关闭并 drain。
- 禁止用 `panic` 处理业务错误；库代码禁止 `log.Fatal`。
- 枚举用自定义类型 + `iota` + `String()`，禁止裸字符串状态。
- 接口由消费方定义，1–3 个方法；"accept interfaces, return structs"。
- 日志用 `log/slog` 字段化，禁止 `log.Printf` 拼接。
- 必须通过 `go vet`、`staticcheck`、`-race`。

### Rust

- 库代码禁止 `unwrap()`/`expect()`；确需时 `expect("原因")` 并证明不变量。
- 错误：库用 `thiserror` 定义领域错误，应用用 `anyhow` + `Context`；禁止吞错。
- 禁止为了过借用检查器无脑 `clone()`；先考虑借用、`Cow`、结构调整。
- `async` 中禁止阻塞调用；阻塞用 `spawn_blocking`。
- `unsafe` 默认禁止；必须隔离并提供 `// SAFETY:` 说明。
- 状态用 `enum`，禁止 `bool` 参数与裸数字；语义用 newtype。
- 时间用 `Duration::from_secs`，禁止裸 `u64`。
- 日志用 `tracing` 的 `span`/字段，禁止 `println!`。
- `clippy` 必须 `-D warnings` 通过；`rustfmt` 必须通过。

### React / TypeScript

- `strict: true`；禁止 `any`，必要时 `unknown` + 类型守卫。
- 禁止用 `useEffect` 做可由渲染期计算的派生状态；副作用必须有清理函数。
- 列表 `key` 禁止用数组下标（可变列表）。
- 服务端状态只用 TanStack Query；禁止把 query 数据复制进 Zustand。
- 禁止组件内手写 `fetch` / 拼 URL；走统一请求层与生成的客户端。
- 组件超过 200 行必须拆；UI 组件不含业务逻辑与请求。
- 颜色/间距/字号必须用设计令牌，禁止硬编码。
- 表单必须有 label；交互元素必须键盘可达；对比度 ≥ 4.5:1。
- 生产代码禁止 `console.*`；错误必须经 ErrorBoundary / 上报通道。

### Vue

- 新代码只用 `<script setup lang="ts">`；组件文件 PascalCase 且多单词。
- `v-if` 与 `v-for` 禁止同元素；`v-for` 必须 `:key` 且不用下标。
- 禁止直接修改 props；用 `emit` 或本地副本。
- 禁止解构 `reactive` 丢失响应性；需要时用 `toRefs`。
- `computed` 优先于方法；`watch` 必须写清 `immediate`/`deep` 与清理。
- Pinia 只通过 action 改 state；禁止把组件/DOM 引用放进 store。
- 禁止 `v-html`（除非白名单 sanitize）；模板内禁止复杂表达式。
- 请求走统一封装；加载/空/错误三态必须处理。
- 路由必须懒加载；权限校验不能只靠前端。

## 3. 常量与魔法值速查

```text
这个字面量表达业务规则吗？        → 是：枚举/领域常量
多处出现或需跨模块一致吗？        → 是：共享常量/契约
随环境/租户/运营变化吗？          → 是：配置/数据字典
单位、精度、时区不明显吗？        → 是：带单位的常量/类型
```

禁止出现的写法：`if (status == 3)`、`sleep(3000)`、`setPageSize(100)`、`"admin"`、`"https://..."`、`"#1890ff"`、`0.8`（阈值）。

## 4. 日志速查

| 节点 | 级别 | 必须包含 |
|---|---|---|
| 请求入口 | INFO（4xx WARN / 5xx ERROR） | `request_id`、`trace_id`、method、route、status、`duration_ms` |
| 外部调用 | INFO/WARN/ERROR | target、status、`duration_ms`、retry |
| 数据库慢查询 | WARN | SQL 指纹、表、`duration_ms` |
| 状态变更 | INFO | 业务键、from、to、operator |
| 消息生产/消费 | INFO | topic、msg_id、`duration_ms` |
| 任务开始/结束 | INFO | job、trigger、`duration_ms` |
| 鉴权失败 | WARN | 原因、IP、user_id、资源 |
| 未捕获异常 | ERROR | 异常类型、堆栈、业务键、`trace_id` |

禁止：字符串拼接、循环内逐条打日志、记录敏感信息、同一异常多层重复记录、用 ERROR 打用户校验失败。

## 5. 提交前自检

```bash
# 按语言执行（示例）
gofmt -l . && go vet ./... && golangci-lint run && go test -race ./...
cargo fmt --check && cargo clippy -- -D warnings && cargo test
./gradlew spotlessCheck check
pnpm lint && pnpm typecheck && pnpm test
```

- [ ] 无新增魔法值；常量命名自解释。
- [ ] 错误全部处理；无空 catch / 无忽略的 err。
- [ ] 外部调用有超时；写操作幂等。
- [ ] 关键节点有日志；无敏感信息。
- [ ] 无新增未使用依赖；无调试代码、`console.log`、`dbg!`。
- [ ] 测试覆盖成功与失败路径，且真实通过。
- [ ] 变更范围最小，无无关文件。
- [ ] 提交信息符合 Conventional Commits。

## 6. AI 常见失败模式（自查清单）

| 失败模式 | 表现 | 纠正 |
|---|---|---|
| 臆造 API | 调用不存在的方法/参数 | 查文档或代码库；不确定就说明 |
| 过度重构 | 顺手改了无关文件 | 回退，只保留任务相关改动 |
| 吞异常 | `catch {}`、`_ = err`、`let _ =` | 处理、包装或注释说明为何忽略 |
| 假测试 | 只断言 200 / 只跑 happy path | 断言业务结果与失败路径 |
| 硬编码 | 本地地址、密钥、测试数据写死 | 走配置与环境变量 |
| 依赖膨胀 | 为一个小功能引入大库 | 用标准库或已有工具 |
| 忽略并发 | goroutine/线程无退出、无上限 | 加 context、errgroup、有界池 |
| 类型逃逸 | `any`、`unwrap`、`@ts-ignore` | 用类型系统表达约束 |
| 日志噪声 | 循环打日志、打印整个对象 | 聚合 + 字段化 + 脱敏 |
| 未验证即交付 | 声称"已修复"但没跑测试 | 跑命令并贴结果 |

## 7. 交付格式

改完后按以下结构回复：

```text
变更：<一句话>
文件：<路径:行号>（只列关键处）
验证：<执行的命令 + 结果>
风险：<兼容性/数据/性能/回滚>（没有则写"无"）
未做：<明确未覆盖的部分>
```
