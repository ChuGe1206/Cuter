# React 开发规范（企业级）

| 项目 | 内容 |
|---|---|
| 版本 | v1.0 |
| 适用范围 | 基于 React 19 + TypeScript 5.x + Vite 的 Web 项目：中后台、C 端页面、内部工具 |
| 基线版本 | React 19.x / TypeScript 5.8+ / Vite 6.x / Node 22 LTS / pnpm 9+ / TanStack Query 5.x / Zustand 5.x / Ant Design 5.x |
| 配套 | 《00-通用规范.md》《06-日志规范.md》《07-常量与配置规范.md》 |
| 规则级别 | 【强制】违反即阻断合并；【推荐】默认遵守，偏离需在 PR 说明理由；【参考】可选最佳实践 |
| 编号 | `REACT-{CAT}-NN`，CAT ∈ NAMING/STRUCT/TYPE/STATE/CONC/LOG/TEST/SEC/PERF/FRAME/DOC/A11Y，全篇唯一 |

---

## 1. 范围与基线

技术栈基线固定为：React 19 + TypeScript 5.8+（strict）+ Vite 6；服务端状态 TanStack Query 5；客户端状态 Zustand 5；表单 React Hook Form + Zod；UI Ant Design 5；API 由 OpenAPI 经 Orval 生成；测试 Vitest + Testing Library + MSW，E2E 用 Playwright；pnpm workspace 管理。偏离任一选型需架构评审，不得在单个仓库内自行替换。

权威参考（有冲突时以此为准）：React 官方文档 <https://react.dev>（Rules of Hooks、You Might Not Need an Effect）、Airbnb React/JSX Style Guide <https://github.com/airbnb/javascript/tree/master/react>、Google TypeScript Style Guide <https://google.github.io/styleguide/tsguide.html>、TanStack Query <https://tanstack.com/query/latest/docs/framework/react/overview>、WCAG 2.2 <https://www.w3.org/TR/WCAG22/> 与 WAI-ARIA APG <https://www.w3.org/WAI/ARIA/apg/>、OWASP ASVS <https://owasp.org/www-project-application-security-verification-standard/>。

自动化配置要点：ESLint 用 flat config 单文件，`typescript-eslint` 开 `strictTypeChecked`；Prettier 只负责格式，不启用格式类 ESLint 规则；`eslint-disable` 必须带原因，PR 新增无原因 disable 即阻断；路径别名在 `tsconfig.paths`、`vite.resolve.alias`、ESLint resolver 三处一致，以 tsconfig 为唯一来源。

```js
// eslint.config.js
import js from '@eslint/js';
import tseslint from 'typescript-eslint';
import reactHooks from 'eslint-plugin-react-hooks';
import reactRefresh from 'eslint-plugin-react-refresh';

export default tseslint.config(
  { ignores: ['dist', 'coverage', 'src/api/generated/**'] },
  js.configs.recommended,
  ...tseslint.configs.strictTypeChecked,
  {
    files: ['**/*.{ts,tsx}'],
    languageOptions: {
      parserOptions: { projectService: true, tsconfigRootDir: import.meta.dirname },
    },
    plugins: { 'react-hooks': reactHooks, 'react-refresh': reactRefresh },
    rules: {
      'react-hooks/rules-of-hooks': 'error',
      'react-hooks/exhaustive-deps': 'error',
      '@typescript-eslint/no-explicit-any': 'error',
      '@typescript-eslint/no-non-null-assertion': 'error',
      '@typescript-eslint/no-floating-promises': 'error',
      '@typescript-eslint/consistent-type-imports': ['error', { fixStyle: 'inline-type-imports' }],
      'react-refresh/only-export-components': ['warn', { allowConstantExport: true }],
      'no-console': ['error', { allow: ['warn', 'error'] }],
    },
  },
);
```

设计令牌（颜色、间距、字号、圆角、阴影、z-index）由设计侧产出，构建成 CSS 变量与 TS 常量，组件只消费令牌、不推导数值；令牌文件是产物，禁止手改。魔法值的判定方法与配置分层详见《07-常量与配置规范.md》。

- **REACT-FRAME-01 【强制】所有包继承 `@repo/tsconfig/react-app.json`，禁止子包放宽 strict 开关或覆盖 `jsx`。** 理由：基线漂移会让类型规则在单仓库内静默失效，评审只需核对 `extends`。
- **REACT-FRAME-02 【强制】CI 依次执行 `pnpm lint`、`pnpm typecheck`、`pnpm test -- --run`、`pnpm build`，任一失败阻断合并。** 理由：这四项覆盖了全部可自动化的强制项，人工评审只处理判断类问题。
- **REACT-FRAME-03 【推荐】新增运行时依赖须在 PR 说明必要性、gzip 体积与许可证，并用 `pnpm why` 排查重复版本。** 理由：前端事故相当比例来自传递依赖的体积与漏洞，而非自写代码。

---

## 2. 命名规范

| 元素 | 规则 | ✅ | ❌ |
|---|---|---|---|
| 组件文件 | PascalCase，与主组件同名 | `OrderDetail.tsx` | `orderDetail.tsx`、`index.tsx` |
| 组件名 | PascalCase 名词短语，不加 `Component`/`Container` 后缀 | `OrderSummary` | `OrderSummaryComponent`、`BaseWrapper` |
| 自定义 Hook | `use` 开头，文件同名 camelCase | `useOrderFilters.ts` | `orderFilters.ts`、`useOrderFiltersHook` |
| 事件 props | `on` + 事件语义 | `onSubmit`、`onPageChange` | `handleSubmit`（作 prop）、`onClickHandler` |
| 内部处理函数 | `handle` + 事件语义 | `handleSubmit` | `submit`、`_onSubmit` |
| 布尔 props | `is`/`has`/`can`/`should` 前缀，禁止否定式 | `isLoading`、`hasNext` | `notLoading`、`isNotDisabled` |
| 常量 | 标量 UPPER_SNAKE_CASE；映射对象 camelCase + `as const` | `PAGE_SIZE`、`orderStatusMap` | `pageSize`、`ORDER_STATUS_MAP`（对象） |
| 类型/接口 | PascalCase，禁止 `I`/`T` 前缀，props 用 `XxxProps` | `Order`、`OrderCardProps` | `IOrder`、`TOrderProps` |
| CSS Module 类 | camelCase | `styles.cardHeader` | `styles['card-header']` |
| 测试文件 | 与被测文件同名 `.test.tsx` | `OrderCard.test.tsx` | `test-order-card.tsx` |

- **REACT-NAMING-01 【强制】统一具名导出，禁止 `export default`；路由懒加载用 `.then` 映射默认导出。** 理由：具名导出可被 IDE 全程重命名追踪，也避免 DevTools 显示 `Unknown`。
- **REACT-NAMING-02 【强制】自定义 Hook 返回具名对象，禁止返回位置数组。** 理由：数组解构在增删字段时静默错位，具名对象让调用方与实现各自演进。
- **REACT-NAMING-03 【强制】布尔值禁止否定式命名（`isNotEmpty`、`disableSubmit`），改用正向语义。** 理由：`!isNotDisabled` 这类双重否定在条件组合中极易读反。
- **REACT-NAMING-04 【推荐】事件 prop 用 `on` 前缀，组件内部实现用 `handle` 前缀，两者不混用。** 理由：评审时据此一眼区分对外契约与内部实现。
- **REACT-NAMING-05 【强制】禁止拼音命名与无共识缩写（`btn`、`lst`、`tmp`、`data1`、`info2`）。** 理由：这类名字不可搜索、不可推断，是技术债的入口。
- **REACT-NAMING-06 【推荐】变量名不携带类型信息（`userList`、`orderStr`），集合语义用复数（`orders`）。** 理由：类型变更后名字会变成谎言。
- **REACT-NAMING-07 【强制】测试用例名用中文行为描述，禁止 `should work`、`test 1`、`renders correctly`。** 理由：失败报告要直接暴露"哪个业务行为坏了"。
- **REACT-NAMING-08 【参考】组件文件与路由 path 保持可对应（`pages/OrderList.tsx` ↔ `/order/list`）。** 理由：定位代码时无需二次搜索路由表。

---

## 3. 常量、魔法值与配置

- **REACT-STRUCT-01 【强制】颜色、间距、字号、圆角、阴影、z-index 只允许来自设计令牌；出现十六进制色值、`rgb(`、裸数值间距即判违反（`0`、`1px` 边框、`100%` 除外）。** 理由：硬编码样式是主题化与暗色模式失效的首要原因。 令牌由构建产物提供（`--space-3: 12px`），组件只写 `padding: var(--space-3)`；反例是 `padding: 12px; color: #1677ff`。

- **REACT-STRUCT-02 【强制】路由 path 与权限码集中定义并用 `as const` 导出；组件内禁止出现路径字面量（`navigate('/order/list')`）。** 理由：路径改名时编译器能定位全部引用，字符串拼接不能。
- **REACT-STRUCT-03 【强制】queryKey 一律由工厂函数生成，禁止在组件内写 `['order', id]` 之类裸数组。** 理由：裸 key 无法被失效逻辑统一管理，会出现"改了数据但列表没刷新"的幽灵 bug。

```ts
// features/order/api/keys.ts
const ORDER_ROOT = ['order'] as const;

export const orderKeys = {
  all: ORDER_ROOT,
  lists: () => [...ORDER_ROOT, 'list'] as const,
  list: (filters: OrderFilters) => [...ORDER_ROOT, 'list', filters] as const,
  detail: (id: string) => [...ORDER_ROOT, 'detail', id] as const,
};
```

- **REACT-STRUCT-04 【强制】环境变量集中在 `src/config/env.ts`，用 Zod 校验后导出 typed 常量；业务代码禁止直接读 `import.meta.env`。** 理由：缺失变量应在构建期失败，而不是在用户点击时抛 `undefined is not a function`。

```ts
// src/config/env.ts
import { z } from 'zod';

const schema = z.object({
  VITE_API_BASE: z.string().url(),
  VITE_SENTRY_DSN: z.string().url().optional(),
  VITE_REQUEST_TIMEOUT_MS: z.coerce.number().int().positive().default(15_000),
});

const parsed = schema.safeParse(import.meta.env);
if (!parsed.success) throw new Error(`环境变量校验失败: ${parsed.error.message}`);

export const env = parsed.data;
```

- **REACT-STRUCT-05 【强制】状态枚举用 union + `as const` 映射对象，禁止 `enum`。** 理由：enum 产生运行时代码、与 `isolatedModules`/`erasableSyntaxOnly` 冲突，且不能参与判别联合的字面量推断（见 TYPE-06）。
- **REACT-STRUCT-06 【强制】超时、轮询间隔、分页大小、防抖阈值、虚拟列表 overscan 必须命名常量并带单位后缀（`_MS`、`_PX`、`_COUNT`）。** 理由：`setTimeout(fn, 300)` 无法排除"300 毫秒写成 300 秒"的笔误。
- **REACT-STRUCT-07 【强制】后端地址与第三方 URL 只允许出现在环境变量与 `endpoints.ts`，禁止散落在组件或请求调用处。** 理由：多环境与灰度域名切换时，散落 URL 是线上事故高发点；详见《07-常量与配置规范.md》。

---

## 4. 代码组织与结构

```text
src/
├─ app/                 # 装配层：路由表、Provider、全局错误边界、布局
├─ features/
│  └─ order/            # 一个业务域一个目录
│     ├─ api/           # queryKey、query hooks、mutation hooks
│     ├─ components/    # 该域私有 UI
│     ├─ model/         # 领域类型、Zod schema、纯函数
│     └─ pages/         # 路由页面（只做编排）
├─ shared/
│  ├─ ui/               # 无业务语义的通用组件
│  ├─ api/              # request 客户端、拦截器、错误映射
│  └─ lib/              # 纯工具（无 React 依赖）
└─ api/generated/       # Orval 产物，禁止手改
```

- **REACT-STRUCT-08 【强制】目录按 feature 切分，禁止全站平铺的 `components/`、`hooks/`、`utils/` 大锅。** 理由：按技术类型分目录会让"改一个需求开六个文件夹"，删除功能时也无法确认残留。
- **REACT-STRUCT-09 【强制】依赖方向单向 `app → features → shared`；feature 之间禁止互相 import。** 理由：跨 feature 直连是循环依赖与耦合失控的起点，用 `eslint-plugin-boundaries` 固化该约束。
- **REACT-STRUCT-10 【强制】`shared/ui` 组件禁止 import feature、请求层或 store，只接收 props 并消费令牌。** 理由：通用组件一旦依赖业务就会被业务改坏，最终谁都不敢动。
- **REACT-STRUCT-11 【强制】单文件 ≤ 200 行、单组件函数体 ≤ 200 行；超出按"取数 / 展示 / 交互"拆分。** 理由：超过该量级后 Hooks 顺序与副作用的阅读成本陡增，评审也难发现遗漏的依赖。
- **REACT-STRUCT-12 【强制】一个文件一个主组件；同文件仅允许 ≤ 30 行且不导出的私有子组件。** 理由：多导出组件会让职责模糊、单测粒度失真，并破坏组件级热更新。
- **REACT-STRUCT-13 【推荐】barrel 文件只允许出现在 `shared/ui/index.ts` 与 `features/*/index.ts`，禁止深层 barrel 与循环 re-export。** 理由：barrel 会让 tree-shaking 失效，并把循环依赖变成运行时 `undefined`。
- **REACT-STRUCT-14 【强制】禁止三级以上相对路径（`../../../`），统一使用 `@/`、`@features/`、`@shared/` 别名。** 理由：相对路径在移动文件后极易指向错误模块。
- **REACT-STRUCT-15 【推荐】类型、常量、纯函数与使用方就近放置（colocation）；被两个以上 feature 使用后才上提到 `shared`。** 理由：过早抽象会把一次性逻辑固化成没人敢删的"公共 API"。
- **REACT-STRUCT-16 【强制】页面组件只做编排（布局 + 组合 + 参数解析），禁止在页面内写数据转换与多分支业务判断。** 理由：页面是最难测试的一层，业务下沉到 `model` 纯函数后才可被单测覆盖。

---

## 5. 类型系统与数据建模

- **REACT-TYPE-01 【强制】`strict` 全开并叠加 `noUncheckedIndexedAccess`、`exactOptionalPropertyTypes`、`noImplicitOverride`、`verbatimModuleSyntax`、`erasableSyntaxOnly`；禁止 `@ts-nocheck` 与批量 `@ts-expect-error`。** 理由：这组开关覆盖空值、可选属性、语法擦除三类最高频的运行时崩溃来源。

```jsonc
// tsconfig.json（关键项）
{
  "compilerOptions": {
    "strict": true,
    "noUncheckedIndexedAccess": true,
    "exactOptionalPropertyTypes": true,
    "noImplicitOverride": true,
    "noFallthroughCasesInSwitch": true,
    "verbatimModuleSyntax": true,
    "erasableSyntaxOnly": true,
    "jsx": "react-jsx",
    "moduleResolution": "bundler"
  }
}
```

- **REACT-TYPE-02 【强制】禁止 `any`（含 `as any`、`<any>`、泛型默认 `= any`）；未知输入用 `unknown` 加类型守卫或 Zod 收窄。** 理由：`any` 把类型检查推迟到运行时，等于在核心链路上关掉编译器。 反例 `function f(x: any) { return x.a.b; }`；正例用 `typeof v === 'object' && v !== null && 'a' in v` 逐层收窄。

- **REACT-TYPE-03 【强制】禁止跨边界的 `as` 断言；只允许在已完成校验的位置做一次窄化，并写 `// safe:` 注释说明依据。** 理由：断言是"我保证"，保证会随接口变更失效，编译器再无提示。
- **REACT-TYPE-04 【强制】禁止滥用非空断言 `!`；`noUncheckedIndexedAccess` 下数组下标必须显式判空。** 理由：`list[0]!.id` 在空数组时直接白屏，而空数组在真实数据里非常常见。
- **REACT-TYPE-05 【强制】类型导入一律用 `import type`（`verbatimModuleSyntax` 下为硬约束）。** 理由：避免类型被当作值导入，导致运行时 "does not provide an export named"。
- **REACT-TYPE-06 【强制】禁止 `enum`、`namespace`、构造函数参数属性；用 union + `as const` 映射对象。** 理由：enum 生成运行时代码、类型不是字面量、不能参与判别联合，且与 `erasableSyntaxOnly` 直接冲突。

```ts
// ❌ enum：运行时产物、类型退化为非字面量、无法直接判别
export enum OrderStatus { Pending, Paid, Shipped }

// ✅ union + as const：零运行时、可判别、可穷尽检查
export const ORDER_STATUS_LABEL = { pending: '待支付', paid: '已支付', shipped: '已发货' } as const;
export type OrderStatus = keyof typeof ORDER_STATUS_LABEL;

interface OrderCardProps {
  order: Order;
  /** 是否展示操作区，默认 true */
  showActions?: boolean;
  children?: React.ReactNode;
  onCancel: (id: string) => void;
}
```

- **REACT-TYPE-07 【强制】组件 props 必须显式 `interface XxxProps`，禁止 `React.FC`；`children` 显式声明 `React.ReactNode`；props 视为只读，禁止赋值或就地 `sort`/`push`。** 理由：`React.FC` 会隐式引入 children、固定返回类型并削弱泛型组件；显式接口让"这个组件收什么"成为可评审的契约。
- **REACT-TYPE-08 【强制】API 响应必须在边界用 Zod `safeParse` 校验并映射为领域类型，禁止把 Orval 生成的 DTO 直接传进组件。** 理由：后端字段改名/置空是必然事件，边界校验把"页面莫名白屏"变成"一条可读的契约错误"。

```ts
// features/order/model/schema.ts
const orderDtoSchema = z.object({
  id: z.string(),
  order_no: z.string(),
  status: z.enum(['pending', 'paid', 'shipped']),
  amount: z.number().int().nonnegative(),
  created_at: z.string(),
});

export function toOrder(input: unknown): Order {
  const parsed = orderDtoSchema.safeParse(input);
  if (!parsed.success) throw new ApiError('INVALID_RESPONSE', parsed.error.issues);
  const dto = parsed.data;
  return { id: dto.id, orderNo: dto.order_no, status: dto.status, amount: dto.amount, createdAt: dto.created_at };
}
```

- **REACT-TYPE-09 【强制】互斥状态用判别联合，禁止用多个布尔 flag 表达同一状态。** 理由：`isLoading`、`isError`、`isEmpty` 的组合有 8 种，其中多数非法且无人处理。
 形如 `{ status: 'loading' } | { status: 'error'; error: ApiError } | { status: 'ready'; data: Order[] }`；反例是 `isLoading` / `isError` / `isEmpty` 三个布尔并存。

---

## 6. 状态与副作用

| 状态类型 | 典型内容 | 归宿 | 禁止做法 |
|---|---|---|---|
| 服务端状态 | 列表、详情、字典、统计 | TanStack Query 缓存 | 复制进 Zustand / useState |
| 客户端全局 | 主题、侧边栏折叠、用户偏好 | Zustand（按域拆 store） | 单个巨型 store |
| URL 状态 | 筛选、分页、排序、Tab、关键词 | `useSearchParams` | 只存组件内存 |
| 表单状态 | 字段值、校验错误、dirty | React Hook Form | 每字段一个 useState |
| 局部 UI | hover、展开、弹窗开关 | `useState` | 提升为全局状态 |

- **REACT-STATE-01 【强制】服务端数据只存在于 TanStack Query 缓存，禁止复制进 Zustand 或组件 state。** 理由：两份真相必然不同步，失效逻辑被绕过，最终出现"列表已刷新、详情还是旧值"。这是最常见但错误、代价也最高的做法。
- **REACT-STATE-02 【强制】`staleTime` 必须按数据性质显式设置：静态字典 30 分钟、列表 30 秒、详情 60 秒、强实时数据 0 且配 `refetchInterval`。** 理由：默认 `staleTime: 0` 会让每次挂载都重新请求，中后台切 Tab 即产生请求风暴。

```ts
// features/order/api/queries.ts
export function useOrderList(filters: OrderFilters) {
  return useQuery({
    queryKey: orderKeys.list(filters),
    queryFn: ({ signal }) => requestJson(orderListSchema, `/orders?${toQuery(filters)}`, { signal }),
    staleTime: 30_000,
    placeholderData: keepPreviousData, // 翻页时保留上一页，避免表格闪空
  });
}
```

- **REACT-STATE-03 【强制】写操作后精准失效相关 key（`invalidateQueries({ queryKey: orderKeys.lists() })`），禁止 `refetch()` 全量刷新或 `location.reload()`。** 理由：全量刷新会丢掉分页与滚动位置，也让"哪些数据受影响"这一知识从代码里消失；`refetch()` 全量刷新是常见但错误的省事写法。
- **REACT-STATE-04 【强制】乐观更新必须完整实现 `onMutate`（写缓存）、`onError`（回滚快照）、`onSettled`（失效重取），三缺一即违反。** 理由：只写不滚会让用户在失败后看到虚假成功，比不加乐观更新更糟。
- **REACT-STATE-05 【强制】Zustand 禁止 `useStore()` 取整个 store，必须用选择器；多字段用 `useShallow`。** 理由：整店订阅会让任意字段变化触发全量重渲，是"越用越卡"的典型来源。
 正例 `const collapsed = useUiStore((s) => s.collapsed)`，多字段用 `useShallow` 包一层；反例 `const state = useUiStore()`。

- **REACT-STATE-06 【强制】筛选、分页、排序、Tab、搜索词一律写入 URL（`useSearchParams`），刷新、分享、浏览器回退必须可复原。** 理由：把可分享的视图状态藏进内存，等于让"把链接发给同事"失效。
- **REACT-STATE-07 【强制】表单统一用 React Hook Form + Zod，禁止用多个 `useState` 手写字段与校验。** 理由：手写表单的校验时机、脏值、重置与每键全表单重渲几乎必然出错。
- **REACT-STATE-08 【强制】受控与非受控二选一并全程一致；禁止 `value` 从 `undefined` 变为有值，或同时传 `value` 与 `defaultValue`。** 理由：中途切换会触发 React 受控告警，并使输入框行为在真实浏览器中不可预测；中途从非受控切到受控是常见但错误的改法。
- **REACT-STATE-09 【强制】派生状态在渲染期直接计算，禁止用 `useEffect` + `setState` 把 props 或其他 state 同步进本地 state；需要整体重置时由父组件换 `key`。** 理由：多一次渲染、多一帧不一致，依赖也容易漏写。这是 React 代码里最常见但错误的写法（参见官方 You Might Not Need an Effect）。

```tsx
// ❌ 常见但错误：effect 同步 props 到 state
function UserCard({ user }: { user: User }) {
  const [name, setName] = useState(user.name);
  useEffect(() => { setName(user.name); }, [user.name]);
  return <span>{name}</span>;
}

// ✅ 渲染期派生；整体重置交给父组件的 key
function UserCard({ user }: { user: User }) {
  return <span>{user.name.trim() || '未命名'}</span>;
}
// 父组件：<UserCard key={user.id} user={user} />
```

- **REACT-STATE-10 【强制】列表 `key` 必须用稳定业务标识（`item.id`）；可变列表禁止用数组 index 或 `Math.random()` 作 key。** 理由：index key 在增删、排序后把旧 DOM 与旧 state 复用到新行上，表现为输入串行、勾选错位，且只在交互后才暴露。纯静态、永不重排的展示列表可豁免，需在 PR 注明。

- **REACT-CONC-01 【强制】Hooks 只在组件或自定义 Hook 顶层调用，禁止出现在条件、循环、提前 return 之后（React 19 的 `use()` 除外）。** 理由：Hooks 依赖调用顺序，条件调用直接导致状态错位，属于不可调试的运行时错误。
- **REACT-CONC-02 【强制】依赖数组必须完整；禁止无原因 `eslint-disable react-hooks/exhaustive-deps`。** 理由：漏依赖产生陈旧闭包，表现为"偶发读到旧值"；必须豁免时写明原因，并把不稳定值移到 ref 或抽成纯函数。
- **REACT-CONC-03 【强制】所有订阅、定时器、事件监听、请求必须返回清理函数；ref 回调如需清理则返回 cleanup。** 理由：StrictMode 下 effect 执行两次，缺清理会直接暴露为重复请求、重复埋点与内存泄漏。
- **REACT-CONC-04 【强制】请求必须支持取消：query 场景透传 `signal`，命令式场景用 `AbortController`；禁止"最后返回者胜"。** 理由：快速切换筛选条件时，慢请求覆盖新结果是列表页最常见的错乱来源。
 反例 `useEffect(() => { fetchDetail(id).then(setDetail); }, [id])`；正例把 `queryFn` 的 `signal` 透传给请求层，命令式场景在 effect 内 `new AbortController()` 并在 cleanup 里 `abort()`。

- **REACT-CONC-05 【强制】`useMemo`/`useCallback` 只在满足任一条件时使用：传给 `memo` 子组件、作为其他 Hook 的依赖、计算确有开销（>1ms 或大数组处理）；否则删除。** 理由：默认全量包裹只增加依赖维护成本，对渲染次数没有帮助，属于典型防御性优化误用，也是常见但错误的"性能优化"。
- **REACT-CONC-06 【推荐】`useRef` 只用于 DOM 引用、跨渲染保存可变值（定时器 id、AbortController）、或读取最新值以规避闭包；禁止用它存渲染所需数据。** 理由：ref 变更不触发渲染，用它承载展示数据会造成"数据变了页面不变"。
- **REACT-CONC-07 【强制】异步回调中基于旧值更新 state 必须用函数式更新（`setCount((c) => c + 1)`）。** 理由：回调闭包捕获的是旧快照，直接 `count + 1` 会丢失中间更新。

---

## 7. 日志与可观测性

本章只规定前端"怎么打点与上报"；后端日志级别、结构化字段字典、跨语言脱敏规则详见《06-日志规范.md》。

- **REACT-LOG-01 【强制】每个一级路由必须包裹 ErrorBoundary，根级再包一层；fallback 必须可操作（重试或返回），禁止白屏。** 理由：渲染期异常只能由边界捕获，没有边界就是整页空白且无上下文。
- **REACT-LOG-02 【强制】必须注册 `window.onerror` 与 `unhandledrejection` 全局监听并上报，禁止只依赖 ErrorBoundary。** 理由：异步回调、定时器、事件处理器中的异常不会冒泡到 React 边界。
- **REACT-LOG-03 【强制】上报统一走 `reportError(error, context)` 单一入口，禁止在组件内散落调用 `Sentry.captureException`；context 至少含 `trace_id`、路由、feature。** 理由：统一入口才能保证采样、脱敏、标签一致，否则监控数据无法聚合。

```tsx
// app/providers/RouteErrorBoundary.tsx
import * as Sentry from '@sentry/react';

export function RouteErrorBoundary({ children }: { children: React.ReactNode }) {
  return (
    <Sentry.ErrorBoundary
      fallback={({ resetError }) => (
        <Result status="error" title="页面加载失败" extra={<Button onClick={resetError}>重试</Button>} />
      )}
      beforeCapture={(scope) => scope.setTag('layer', 'route')}
    >
      {children}
    </Sentry.ErrorBoundary>
  );
}
```

```ts
// shared/lib/report.ts
export function reportError(error: unknown, context: Record<string, unknown> = {}) {
  Sentry.captureException(error, { tags: { trace_id: getTraceId() }, extra: context });
}

window.addEventListener('error', (e) => reportError(e.error, { source: 'window.error' }));
window.addEventListener('unhandledrejection', (e) => reportError(e.reason, { source: 'unhandledrejection' }));

Sentry.init({
  dsn: env.VITE_SENTRY_DSN,
  tracesSampleRate: 0.1,
  beforeSend(event) {
    if (event.request?.headers) delete event.request.headers.authorization;
    return scrubPII(event); // 删除 token/phone/idCard/bankCard 等键
  },
});
```

- **REACT-LOG-04 【强制】`beforeSend` 必须做 PII 脱敏：token、Cookie、手机号、身份证、银行卡、详细地址、`authorization` 头一律不得进入事件体。** 理由：错误监控平台是最易被忽视的数据出境通道，一次泄露可能触发合规问题。
- **REACT-LOG-05 【强制】埋点事件名格式 `模块.对象.动作`（如 `order.detail.submit`），字段由 Zod schema 定义并在开发环境校验。** 理由：事件名随手指定的结果是同名不同义、同义不同名，分析时无法落表。
- **REACT-LOG-06 【强制】生产构建禁止 `console.log/debug/info`；`console.warn/error` 仅用于不可恢复错误且必须同时上报。** 理由：控制台输出会泄露内部状态，并在低端设备上造成可观测的性能损耗。
- **REACT-LOG-07 【强制】禁止把整个 props、响应体或表单值直接上报，只上报白名单字段。** 理由：体积与隐私双重风险，大对象还会让监控平台的检索与聚类失效。
- **REACT-LOG-08 【推荐】用 `web-vitals` 采集 LCP/INP/CLS 并按路由上报；错误采样 100%、性能采样 10%、行为埋点按业务量调整。** 理由：性能问题必须能定位到具体页面，全局平均值没有行动价值。

---

## 8. 测试与质量门禁

- **REACT-TEST-01 【强制】测试文件与被测文件同目录、同名加 `.test.tsx`；`describe` 用组件或函数名，`it` 用中文行为描述。** 理由：文件就近让"改代码时顺手改测试"成为默认动作。
- **REACT-TEST-02 【强制】查询优先级 `getByRole` > `getByLabelText` > `getByPlaceholderText` > `getByText` > `getByTestId`；`getByTestId` 只在无无障碍语义时使用。** 理由：按角色查询等价于顺带断言可访问性，并让测试对 DOM 结构重构免疫。
- **REACT-TEST-03 【强制】交互一律用 `userEvent.setup()`，禁止 `fireEvent`（仅在无 user-event 等价物的底层事件上例外）。** 理由：`fireEvent` 只派发单一事件，跳过焦点、键盘、指针的真实序列，会放过大量真实缺陷。
- **REACT-TEST-04 【强制】网络请求一律由 MSW 拦截；禁止用 `vi.mock` 替换请求层或 query hooks 来"制造"数据。** 理由：mock 模块会把加载态、错误码、竞态等真实路径全部跳过，测试通过但线上照旧出错。
- **REACT-TEST-05 【强制】禁止断言实现细节：不读组件内部 state、不调用内部方法、不断言 CSS 类名与 DOM 层级。** 理由：这类测试在重构时全部变成噪声，最终导致团队删测试而不是改代码。

```tsx
// features/order/pages/OrderList.test.tsx
it('无订单时展示引导文案，点击后可触发新建', async () => {
  server.use(http.get('/api/orders', () => HttpResponse.json({ items: [], total: 0 })));
  const onCreate = vi.fn();
  render(<OrderList onCreate={onCreate} />, { wrapper: TestProviders });

  expect(await screen.findByText('还没有订单')).toBeInTheDocument();
  await userEvent.setup().click(screen.getByRole('button', { name: '新建订单' }));
  expect(onCreate).toHaveBeenCalledOnce();
});
```

- **REACT-TEST-06 【强制】禁止用快照测试覆盖整页或大组件；仅允许对输出稳定、体积小的纯展示片段（≤20 行）使用。** 理由：大快照的 diff 无人逐行阅读，评审会退化为无脑 approve。
- **REACT-TEST-07 【强制】关键路径必须有 Playwright E2E：登录、核心 CRUD、提交、权限拦截；每个 feature 至少一条，登录态用 `storageState` 复用。** 理由：单元测试覆盖不了路由、鉴权、真实网络与浏览器行为的组合。
- **REACT-TEST-08 【强制】覆盖率口径：`features/**` 行覆盖 ≥70%、分支 ≥60%；`shared/lib` ≥90%；排除 `api/generated`、类型文件与配置文件。禁止用 ignore 注释凑数。** 理由：按目录设阈值比追求全局数字更能反映真实风险分布。
- **REACT-TEST-09 【强制】异步断言用 `findBy*` / `waitFor`，禁止 `setTimeout` 固定等待。** 理由：固定等待在 CI 慢机上必然 flaky，且掩盖真正的时序缺陷。
- **REACT-TEST-10 【强制】PR 门禁顺序：lint → typecheck → unit（含覆盖率）→ build → bundle 预算 → E2E 冒烟，任一失败不得合并。** 理由：按修复成本从低到高排列，能在最便宜的位置拦下问题。

---

## 9. 安全与性能红线

- **REACT-SEC-01 【强制】禁止 `dangerouslySetInnerHTML`；富文本必须经 DOMPurify 白名单净化并收敛到单一 `SafeHtml` 组件。** 理由：这是 React 应用中 XSS 的头号入口，绕过它的唯一合法方式是单点净化后可审计。

```tsx
// shared/ui/SafeHtml.tsx
import DOMPurify from 'dompurify';

const ALLOWED = { ALLOWED_TAGS: ['b', 'i', 'em', 'strong', 'p', 'br', 'ul', 'li', 'a'], ALLOWED_ATTR: ['href', 'title'] };

export function SafeHtml({ html }: { html: string }) {
  const clean = useMemo(() => DOMPurify.sanitize(html, ALLOWED), [html]);
  return <div dangerouslySetInnerHTML={{ __html: clean }} />;
}
```

- **REACT-SEC-02 【强制】禁止把用户输入拼进 `href`、`src`、`window.open`；跳转目标必须经白名单校验，拒绝 `javascript:`、`data:` 与非预期域。** 理由：开放重定向与协议注入是钓鱼与凭据窃取的常用链路，常出现在"返回上一页"的参数里。
- **REACT-SEC-03 【强制】禁止把 access token 写入 `localStorage`/`sessionStorage`；使用 httpOnly + Secure Cookie，或仅存内存并在刷新时静默续期。** 理由：任意一个 XSS 都能读空存储，而 httpOnly 让脚本无法触达凭据。
- **REACT-SEC-04 【强制】依赖安全：CI 执行 `pnpm audit --prod`，高危直接阻断；新增依赖需评审维护活跃度、许可证与体积。** 理由：前端供应链攻击面主要来自传递依赖，而非直接依赖。
- **REACT-SEC-05 【强制】CSP 与安全响应头由服务端/网关下发；前端禁止内联 `<script>`，禁止把密钥写入任何 `VITE_` 变量。** 理由：`VITE_` 前缀变量会被打进浏览器产物，等同于公开。
- **REACT-SEC-06 【强制】代码、注释、测试快照、mock 数据中禁止出现真实密钥、内网地址与真实用户数据。** 理由：仓库历史无法真正删除，泄露后只能靠轮换凭据止损。

- **REACT-PERF-01 【强制】每个一级路由必须 `lazy` + `Suspense` 做代码分割，页面组件禁止静态 import 进路由表。** 理由：不分割意味着任一页面新增依赖都抬高全站首屏成本。
 正例：`const OrderList = lazy(() => import('@/features/order/pages/OrderList').then((m) => ({ default: m.OrderList })))`，路由 `element` 外层包 `<Suspense fallback={<PageSkeleton rows={8} />}>`。

- **REACT-PERF-02 【强制】包体预算：首屏 JS ≤ 200 KB gzip、单路由 chunk ≤ 150 KB gzip、首屏 CSS ≤ 60 KB gzip；CI 用 `rollup-plugin-visualizer` 出报告，超预算阻断。** 理由：没有预算的"顺手加个库"会以每次几十 KB 累积，评审时无人能感知。
- **REACT-PERF-03 【强制】超过 100 行的列表必须虚拟化（`@tanstack/react-virtual`），禁止渲染全量 DOM。** 理由：DOM 节点数是中后台卡顿的第一主因，输入延迟随行数线性恶化。
- **REACT-PERF-04 【强制】图片必须声明 `width`/`height`（或 `aspect-ratio`），首屏外一律 `loading="lazy"`，优先 `avif`/`webp`。** 理由：未声明尺寸的图片是 CLS 超标的主要来源，也是慢网下的体验断点。
- **REACT-PERF-05 【强制】Web Vitals 目标：LCP ≤ 2.5s、INP ≤ 200ms、CLS ≤ 0.1（真实用户 p75），按路由上报并纳入发布看板。** 理由：这三项是核心指标，也对应"快 / 卡 / 跳"三种真实体感。
- **REACT-PERF-06 【推荐】`memo`/`useMemo`/`useCallback` 只在 Profiler 证明存在无效重渲、或 props 引用稳定性是语义要求时添加；项目若启用 React Compiler（`babel-plugin-react-compiler`），禁止手写这三者。** 理由：手工缓存与编译器混用会互相抵消，收益为负。

| 指标 | 预算 / 目标 | 采集方式 | 超限处理 |
|---|---|---|---|
| 首屏 JS | ≤ 200 KB gzip | `rollup-plugin-visualizer` | CI 阻断 |
| 单路由 chunk | ≤ 150 KB gzip | 同上 | CI 阻断 |
| 首屏 CSS | ≤ 60 KB gzip | 同上 | 告警 |
| LCP（p75） | ≤ 2.5 s | `web-vitals` → 监控 | 排期优化 |
| INP（p75） | ≤ 200 ms | 同上 | 排期优化 |
| CLS（p75） | ≤ 0.1 | 同上 | 排期优化 |

---

## 10. 框架与工程实践

- **REACT-FRAME-04 【强制】路由集中声明（`createBrowserRouter`），页面组件不得自行 `navigate` 到硬编码路径，统一走 STRUCT-02 定义的路由常量。** 理由：路由表是唯一事实来源，散落跳转会让权限与埋点无法统一挂载。
- **REACT-FRAME-05 【强制】权限校验分两层：路由守卫（无权限展示 403 页面）+ 操作点权限（按钮/菜单项级）；禁止只靠隐藏入口实现权限。** 理由：隐藏不是拦截，用户可直接输 URL 或调用接口。
- **REACT-FRAME-06 【强制】401 由请求层单点处理（刷新令牌或跳登录并保留回跳地址），组件禁止处理 401。** 理由：每个组件各写一遍，必然出现重复弹窗与回跳地址丢失。
- **REACT-FRAME-07 【强制】所有请求经 `shared/api/request.ts`（统一 baseURL、trace_id、超时、错误码映射、取消）；组件内禁止手写 `fetch`/`axios` 与字符串拼 URL。** 理由：拦截器承载鉴权、重试、取消与错误规范化，绕过它就是绕过全部工程保障，是常见但错误的"先跑通再说"。

```ts
// shared/api/request.ts
let refreshing: Promise<void> | null = null;

export async function request(path: string, init: RequestInit = {}): Promise<unknown> {
  const timeout = AbortSignal.timeout(env.VITE_REQUEST_TIMEOUT_MS);
  const signal = init.signal ? AbortSignal.any([init.signal, timeout]) : timeout;
  const res = await fetch(`${env.VITE_API_BASE}${path}`, {
    ...init,
    signal,
    credentials: 'include',
    headers: { 'Content-Type': 'application/json', 'X-Trace-Id': getTraceId(), ...init.headers },
  });
  if (res.status === 401) {
    refreshing ??= refreshToken().finally(() => { refreshing = null; });
    await refreshing; // 单飞：并发 401 只刷新一次
    return request(path, init);
  }
  if (!res.ok) throw mapHttpError(res.status, await res.json().catch(() => null));
  return (await res.json()) as unknown; // 由调用方 schema 校验
}
```

- **REACT-FRAME-08 【强制】错误码必须映射为领域错误（`ApiError`），UI 只消费 `message`/`code`；禁止把后端原始报文直接展示给用户。** 理由：原始报文含内部细节与字段名，既泄密又不可读，也无法被统一文案覆盖。
- **REACT-FRAME-09 【强制】加载、空、错误三态必须显式处理；禁止用 `if (!data) return null` 糊过去。** 理由：该写法把"空列表"与"加载中"合并成同一种白屏，用户无法判断该等待还是该录入。
- **REACT-FRAME-10 【强制】表单用 RHF + Zod，schema 与领域类型同源（`z.infer`），提交前 `safeParse`；字段错误用 `Form.Item` 的 `help` 呈现。** 理由：独立维护一份校验逻辑，必然与后端规则漂移。 形态：`z.object({ amount: z.coerce.number().positive() })` → `useForm<z.infer<typeof schema>>({ resolver: zodResolver(schema) })`；字段错误经 `Controller` 的 `fieldState.error.message` 交给 `Form.Item` 的 `help`。

- **REACT-FRAME-11 【推荐】面向用户的文案一律走 i18n（`t('order.submit')`），禁止在 JSX 中硬编码中文；日期、数字、货币用 `Intl` 格式化。** 理由：文案散落是国际化返工的唯一来源，也让文案评审无法集中进行。
- **REACT-FRAME-12 【强制】样式方案为 CSS Modules + 令牌变量；禁止用 `!important` 覆盖 antd 主题，必须改 `ConfigProvider` 的 `theme.token`/`components`。** 理由：`!important` 会引发优先级军备竞赛，并在下一次组件库升级时集体失效。
- **REACT-FRAME-13 【强制】依赖锁定：lockfile 入库，CI 使用 `--frozen-lockfile`；依赖升级单独 PR，不与业务改动混提。** 理由：混合 PR 出问题时无法二分定位，回滚也只能整体回滚。
- **REACT-FRAME-14 【推荐】用 `husky` + `lint-staged` 在 pre-commit 对暂存文件跑 ESLint、Prettier 与增量类型检查。** 理由：把问题拦在本地比拦在 CI 便宜一个数量级，也让评审聚焦设计而非格式。
- **REACT-FRAME-15 【强制】路径别名在 `tsconfig.paths`、`vite.resolve.alias`、ESLint import resolver 三处一致，以 tsconfig 为唯一来源。** 理由：三处不一致会出现"编辑器能跳转但构建报错"，极大消耗排障时间。
- **REACT-A11Y-01 【强制】优先使用语义标签（`button`/`nav`/`main`/`table`/`label`），禁止用 `div` + `onClick` 模拟按钮。** 理由：语义标签自带键盘、焦点与读屏行为，手写模拟永远缺一项。
- **REACT-A11Y-02 【强制】表单控件必须有关联 `label`（`htmlFor` + `id` 或 `aria-label`）；占位符不能替代标签。** 理由：读屏用户与浏览器自动填充都依赖标签，占位符在输入后即消失。
- **REACT-A11Y-03 【强制】键盘可达：交互元素可 Tab 聚焦；自定义弹窗必须有焦点陷阱与关闭后焦点归还；Tab 组件用 roving tabindex + 方向键。** 理由：键盘用户占比不高但流失率极高，且这是 WCAG 2.2 AA 的硬要求。
- **REACT-A11Y-04 【强制】`aria-*` 只在语义不足时使用且必须正确：禁止给可聚焦元素加 `aria-hidden`，禁止 `role="button"` 却不实现键盘事件。** 理由：错误的 ARIA 比没有 ARIA 更糟，它会向读屏播报错误信息。
- **REACT-A11Y-05 【强制】正文文本对比度 ≥ 4.5:1，大号文本 ≥ 3:1；交互目标最小 24×24 CSS px。** 理由：对比度与点击区域是最容易量化、也最常被设计稿忽略的两项。
- **REACT-A11Y-06 【推荐】尊重 `prefers-reduced-motion`：动画与自动播放必须提供关闭路径。** 理由：前庭功能障碍用户会因视差与大位移动画产生生理不适。
- **REACT-DOC-01 【推荐】导出的组件与 Hook 必须有 JSDoc：一句话用途；Hook 额外给 `@example`；非自解释 props 加行内注释。** 理由：IDE 悬浮提示是最高频的文档消费场景，写在这里的注释才真的被读到。
- **REACT-DOC-02 【强制】禁止提交注释掉的死代码与无主 `// TODO`；TODO 必须写成 `// TODO(name): 原因与计划`。** 理由：注释代码无法被编译器校验，会随重构腐烂成误导信息。
- **REACT-DOC-03 【参考】架构级决策（引入新状态库、替换请求层、更换样式方案）补一份 ADR，并在 PR 描述中引用。** 理由：规范的例外必须留下理由，否则下一次评审会重新争论同一件事。

---

## 11. 反模式 Top 10

| 反模式 | 后果 | 正确做法 | 规则 |
|---|---|---|---|
| 用 `useEffect` 把 props 同步进 state | 多一次渲染、首帧闪烁、依赖易漏 | 渲染期派生；重置用 `key` | STATE-09 |
| 列表用数组 index 作 key | 增删排序时 DOM 复用错乱、受控值串行 | 用稳定业务 id | STATE-10 |
| `useMemo`/`useCallback` 全量包裹 | 依赖维护成本高于收益，代码噪声 | 只在有实测收益或语义要求时用 | CONC-05 |
| 把 query 数据复制进 Zustand | 双份真相、失效不同步 | 组件直接读 query 缓存 | STATE-01 |
| 组件内手写 `fetch` 与拼 URL | 鉴权、取消、错误码、trace 全绕过 | 统一 request 层 + query | FRAME-07 |
| `useStore()` 取整个 store | 任意字段变化全量重渲 | 选择器 + `useShallow` | STATE-05 |
| `any` + `as` 抹平类型 | 崩溃点从编译期后移到用户现场 | `unknown` + 守卫 / Zod | TYPE-02 |
| 无原因 disable `exhaustive-deps` | 陈旧闭包、偶发读到旧值 | 重构依赖或移入 effect | CONC-02 |
| 三态只处理 loading | 空数据与失败都是白屏 | 显式 loading / empty / error | FRAME-09 |
| 整页快照测试 | 无意义 diff、评审疲劳、测试被删 | 行为断言（`getByRole`） | TEST-06 |

---

## 12. 提交前自检清单

必须（任一未勾选不得提 PR）：

- [ ] REACT-FRAME-02：`pnpm lint && pnpm typecheck && pnpm test -- --run && pnpm build` 全绿
- [ ] REACT-TYPE-02：零新增 `any` / `as any` / `@ts-ignore`
- [ ] REACT-TYPE-03：无跨边界 `as`，必要窄化已写 `// safe:` 注释
- [ ] REACT-TYPE-07：新组件有显式 `XxxProps`，`children` 已声明，无 props 变更
- [ ] REACT-TYPE-08：新增接口响应已用 Zod 校验并映射为领域类型
- [ ] REACT-NAMING-01：全部具名导出，无 `export default`
- [ ] REACT-STRUCT-11：无文件超过 200 行、无组件函数超过 200 行
- [ ] REACT-STRUCT-14：无三级以上相对路径，别名已生效
- [ ] REACT-STRUCT-01：无硬编码颜色/间距/字号，全部走令牌
- [ ] REACT-STATE-01：未把服务端数据复制进 Zustand 或本地 state
- [ ] REACT-STATE-02：新增 query 已显式设置 `staleTime`
- [ ] REACT-STATE-09：未用 `useEffect` 同步 props/state
- [ ] REACT-CONC-03：新增订阅/定时器/请求均有清理函数
- [ ] REACT-CONC-04：新增请求支持 `signal` 取消
- [ ] REACT-FRAME-07：无组件内手写 `fetch` 与字符串拼 URL
- [ ] REACT-FRAME-09：新页面 loading / empty / error 三态均已实现
- [ ] REACT-LOG-01：新增一级路由已包裹 ErrorBoundary
- [ ] REACT-LOG-06：无残留 `console.log`，生产构建无调试输出
- [ ] REACT-SEC-01：无新增 `dangerouslySetInnerHTML`
- [ ] REACT-SEC-03：未把 token 写入 Web Storage
- [ ] REACT-SEC-06：代码与 mock 数据中无真实密钥、内网地址、真实用户数据
- [ ] REACT-TEST-02：新增测试用语义查询，无 `getByTestId` 兜底
- [ ] REACT-TEST-04：网络由 MSW 拦截，无 `vi.mock` 替换请求层
- [ ] REACT-PERF-02：bundle 报告未超预算（首屏 JS ≤ 200 KB gzip）

建议（偏离请在 PR 说明）：

- [ ] REACT-A11Y-02：新增表单项均有 `label` 关联
- [ ] REACT-A11Y-03：新增弹窗/下拉可用键盘完整操作，焦点能归还
- [ ] REACT-A11Y-05：新增文本与背景对比度 ≥ 4.5:1
- [ ] REACT-PERF-03：新增长列表（>100 行）已虚拟化
- [ ] REACT-STATE-06：可分享的筛选/分页状态已写入 URL
- [ ] REACT-DOC-02：无注释掉的死代码与无主 TODO
