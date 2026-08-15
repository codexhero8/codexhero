# codexhero Codex CLI / ChatGPT 桌面端检测改良计划

## 目标结果

修复 macOS 上“ChatGPT 桌面端正在运行且内置 Codex 可用，但 codexhero 显示未检测到 Codex”的问题。

完成后，codexhero 必须把以下安装形态统一识别为“Codex 可用”：

1. `PATH` 中的独立 Codex CLI。
2. `/opt/homebrew/bin/codex` 或 `/usr/local/bin/codex`。
3. 独立 `Codex.app` 内的可执行文件。
4. `/Applications/ChatGPT.app/Contents/Resources/codex`。
5. `~/Applications/ChatGPT.app/Contents/Resources/codex`。

检测是只读操作。它不得创建 `~/.codex`、写配置、保存 API Key 或启动接入事务。

## 当前证据

- 本机实际存在：`/Applications/ChatGPT.app/Contents/Resources/codex`。
- 该文件执行 `--version` 返回：`codex-cli 0.147.0-alpha.6.5`，满足当前最低版本 `0.144.0`。
- 本机没有 `/Applications/Codex.app/Contents/MacOS/Codex`、`/opt/homebrew/bin/codex` 或 `/usr/local/bin/codex`。
- Finder 启动的桌面应用不能依赖用户终端中的 PATH/alias，因此只搜索 shell CLI 会产生当前误报。
- 工作区已经有一个未验证的 `detector.rs` 草稿，加入了 ChatGPT bundle 路径和“旧 CLI 后继续找”的雏形。执行时应审阅并补全，不再另起一套检测器。
- `apps/desktop/src-tauri/tauri.conf.json` 中未提交的图标改动与本计划无关，执行时保持原样，不纳入本次提交。

## 工程评审结论

### Architecture

1. **[P1] (confidence: 10/10)** `crates/codexhero-core/src/detector.rs:144-149` 把配置目录存在性当成安装前提。

   触发行：`if !self.codex_home.is_dir() { return Err(...CodexNotInstalled); }`

   结果是：有效的 ChatGPT 内置 Codex 在首次运行、尚未生成 `~/.codex` 时仍会被误报为未安装。推荐拆开“可执行文件发现”和“配置目录准备”；只有用户点击接入后，配置事务才允许创建目录。

2. **[P1] (confidence: 10/10)** `apps/desktop/src-tauri/src/lib.rs:496-499` 丢弃检测失败原因。

   触发行：`Err(_) => (false, None)`

   结果是版本过低和完全没找到都会显示同一页面。推荐在现有状态 DTO 中加入明确的 `codexDetectionStatus`，不复用配置事务的 `error` 字段。

3. **[P2] (confidence: 9/10)** `crates/codexhero-core/src/detector.rs:77-99` 只用 `pgrep -x Codex` 判断运行状态。

   触发行：`c.args(["-x", "Codex"]);`

   ChatGPT 内置 Codex 的宿主进程是 ChatGPT。推荐先验证可执行文件，再依据已选中的 bundle 类型检查 `ChatGPT` 或 `Codex` 进程；窗口存在不能替代 CLI 版本验证。

### Code Quality

1. **[P1] (confidence: 10/10)** `crates/codexhero-core/src/detector.rs:108-125` 的草稿没有检查 `--version` 退出码，也没有单候选超时。

   触发行：`Command::new(&executable).arg("--version").output().await`

   一个损坏、阻塞或返回非零但 stderr 含版本号的候选可能拖住启动或被错误接受。推荐给每个候选设置 3 秒上限，只接受成功退出且能解析出兼容 SemVer 的输出。

2. **[P2] (confidence: 9/10)** 候选来源会重叠，例如 PATH 已包含 `/opt/homebrew/bin` 时同一文件会执行两次。

   推荐在保持优先级的前提下去重，不引入新服务或依赖。

### Tests

当前草稿只覆盖了 ChatGPT 路径存在于候选表、以及旧 CLI 后可选择新 CLI。缺少本次回归真正需要的分支：Finder 风格 PATH、`~/.codex` 不存在、非零退出、解析失败、超时、全部版本过低、运行中的 ChatGPT 宿主、状态 DTO 和用户可见文案。

### Performance

检测复杂度保持为小规模有界候选列表 `O(n)`。不使用 `mdfind`、全盘扫描或新守护进程。最大等待时间由“候选数 × 3 秒”约束；发现首个兼容候选后立即停止。

## What already exists

- `NativeCodexEnvironment::candidates`：已有 PATH、Homebrew、独立 App 和 Windows CLI 候选框架，继续复用。
- `NativeCodexEnvironment::parse_version`：已有 SemVer 解析，继续复用。
- `ErrorCode::CodexNotInstalled` / `CodexVersionTooOld`：已有脱敏错误语义，不新造并行错误体系。
- `get_deepseek_state`：已有统一状态入口，只扩充检测结果，不增加第六个 Tauri 命令。
- `DefaultScreen`：已有前置条件页和“重新检测 Codex”动作，只调整状态文案。
- Vitest、Playwright、Rust 测试：测试基础设施完整，不新增依赖。

## 设计边界

### In scope

- macOS 独立 CLI、独立 Codex App、ChatGPT App 内置 Codex 的只读发现和版本验证。
- Finder 启动时不依赖终端 PATH。
- 多候选容错、顺序去重、退出码检查和单候选超时。
- 区分 `ready`、`not_found`、`version_too_old` 三种用户状态。
- ChatGPT/Codex 宿主运行状态判断。
- Rust、前端单测、浏览器 E2E 和真实 macOS 安装包冒烟验证。

### NOT in scope

- 不把“ChatGPT 窗口正在运行”直接当成 Codex 可用证据；必须执行内置 CLI 的 `--version`。
- 不修改 DeepSeek 配置事务、安全存储、恢复流程或五命令边界。
- 不恢复多模型、Provider 管理器、插件或 Skill 市场。
- 不使用 Spotlight、`mdfind` 或全盘搜索未知可执行文件。
- 不在没有真实 Windows 安装证据时猜测版本化 `WindowsApps` 路径；Windows 独立 CLI 检测保持不回归，ChatGPT Windows bundle 发现单列真实 Windows 后续门禁。
- 不把 unsigned/ad-hoc 本地包称为可发布版本；签名、notarization 与本检测修复分开验收。

## 数据流

```text
应用启动 / 用户点击“重新检测”
              |
              v
     get_deepseek_state（只读）
              |
              v
 NativeCodexEnvironment::detect
              |
              +--> 构造有序候选
              |      PATH CLI
              |      Homebrew/local CLI
              |      Codex.app
              |      ChatGPT.app embedded codex
              |
              +--> 保序去重
              |
              +--> 每个候选执行 `--version`（最长 3 秒）
                     |
                     +--> 不存在 / 非零 / 无法解析 / 超时 --> 跳过
                     +--> 版本 < 0.144.0                --> 记录 outdated，继续
                     +--> 版本兼容                       --> 选择并停止
                              |
                              +--> ChatGPT bundle --> 检查 ChatGPT 进程
                              +--> 其他来源       --> 检查 Codex 进程
                              |
                              v
                 codexDetectionStatus + version
                              |
             +----------------+----------------+
             |                |                |
           ready       version_too_old      not_found
             |                |                |
       API Key 首页      明确升级提示       明确安装提示
```

## 实施任务

### T1（P1）收敛检测契约

文件：`crates/codexhero-core/src/detector.rs`

- 先审阅当前未提交草稿，保留正确的 ChatGPT bundle 候选和兼容候选回退。
- 删除 `detect()` 对 `codex_home.is_dir()` 的安装前置判断。
- 确保只读检测不会隐式创建 `~/.codex`。
- 保留候选优先级：PATH → 标准 CLI 路径 → App bundles；保序去重。
- 对每个候选执行 `--version`，使用 3 秒超时并要求成功退出。
- 旧候选、损坏候选或超时候选不得阻止后续兼容候选。
- 若至少发现一个可解析但过旧的 Codex，且没有兼容候选，返回 `CodexVersionTooOld`；否则返回 `CodexNotInstalled`。

验收：候选选择是确定性的，不新增依赖，不扫描未知目录。

### T2（P2）修正宿主运行判断

文件：`crates/codexhero-core/src/detector.rs`

- 让运行检查接收已经验证的 executable。
- executable 位于 `ChatGPT.app` 时检查 `ChatGPT`；独立 App/CLI 检查 `Codex`。
- 运行状态只作为启动/重启提示证据，不影响 executable 是否可用。

验收：ChatGPT 正在运行时 `CodexInstallation.running == true`；ChatGPT 未运行但 CLI 兼容时仍返回安装可用。

### T3（P1）保留检测失败语义

文件：`apps/desktop/src-tauri/src/lib.rs`、`apps/desktop/src/api/types.ts`

- 在 `DeepSeekState` 增加 `codexDetectionStatus: "ready" | "not_found" | "version_too_old"`。
- 保留 `codexInstalled` 和 `codexVersion` 兼容现有调用方。
- 不把检测错误塞入配置恢复/NeedsAttention 的 `error` 字段。
- 不增加 Tauri 命令；仍由 `get_deepseek_state` 和“重新检测”复用同一链路。

验收：三个状态通过 serde camelCase 后与 TypeScript 类型一致。

### T4（P2）改良前置页文案和重新检测交互

文件：`apps/desktop/src/App.tsx`、`apps/desktop/src/components/Screens.tsx`、`apps/desktop/src/api/mock.ts`

- `ready`：进入 API Key 首页，反馈“检测到 Codex {version}”。
- `version_too_old`：显示“已找到 Codex，但版本低于 0.144.0”，唯一主动作仍为重新检测，并给出升级说明。
- `not_found`：显示“未找到 Codex CLI 或 ChatGPT 桌面端内置 Codex”，不再让 ChatGPT 用户误以为必须另装 Codex.app。
- 检测中禁用重复点击；完成后焦点和 `aria-live` 反馈保持可访问。
- 不展示可执行文件完整路径，避免把用户名等本地路径带入截图或诊断。

验收：每个状态最多一个主动作，页面不出现配置已修改或 Key 已保存的误导信息。

### T5（P1）补全 Rust 回归测试

文件：`crates/codexhero-core/src/detector.rs`

新增或补齐：

- sanitized PATH + `/Applications/ChatGPT.app/.../codex` 可识别。
- `~/Applications/ChatGPT.app/.../codex` 可识别。
- `~/.codex` 不存在但可执行文件有效时仍返回 ready，且检测后目录仍不存在。
- 旧 CLI 在前、兼容 ChatGPT CLI 在后时选择兼容候选。
- 非零退出且 stderr 含版本号时不得接受。
- malformed output、无法执行和超时会跳过并继续。
- 全部可解析候选过旧返回 `CodexVersionTooOld`。
- 完全没有有效候选返回 `CodexNotInstalled`。
- ChatGPT bundle 和独立 Codex 的运行进程判断分别正确。

验收：本次用户回归必须由失败测试先锁定，再实现通过。

### T6（P1）补全前端与 E2E 状态覆盖

文件：`apps/desktop/src/App.test.tsx`、`tests/e2e/deepseek-flow.spec.ts`

- 单测覆盖 ready/not_found/version_too_old 的渲染和重新检测状态转换。
- E2E 覆盖从 prerequisite 点击“重新检测”后进入 API Key 首页。
- E2E 覆盖版本过低时不会错误进入 API Key 页。
- E2E 断言检测失败不会调用 connect、不会保存 Key，也不会展示“配置已修改”。

验收：所有用户可见检测分支都有行为断言，不以截图存在作为唯一证明。

### T7（P1）真实 macOS Finder 冒烟验收

不改代码文件；使用构建产物和本机真实 ChatGPT App。

1. 使用 Finder 打开构建后的 codexhero，不从终端继承 PATH。
2. 保持 ChatGPT 桌面端安装且正在运行，不安装独立 Codex CLI/App。
3. 点击“重新检测 Codex”。
4. 必须显示兼容版本并进入 API Key 首页。
5. 检测前后比较 `~/.codex` 文件清单和哈希；检测本身不得产生写入。
6. 关闭并重开 codexhero，再次验证结果稳定。

验收：只有这一真实 Finder 场景通过后，才可对用户宣称当前误报已修复。

## 测试覆盖图

```text
CODE PATHS                                             USER FLOWS
[PLAN ★★★] candidates()                               [PLAN →E2E] Finder 启动，无 shell PATH
  ├── PATH CLI                                          ├── ChatGPT 内置 CLI 被识别
  ├── standard CLI                                      ├── 点击重新检测
  ├── Codex.app                                         └── 进入 API Key 首页
  └── ChatGPT.app

[PLAN ★★★] detect_candidates()                        [PLAN →E2E] 版本过低
  ├── missing file       -> continue                    ├── 显示明确升级说明
  ├── command timeout    -> continue                    └── 不进入接入页
  ├── non-zero exit      -> continue
  ├── malformed version  -> continue                  [PLAN →E2E] 未找到
  ├── outdated version   -> remember + continue         ├── 显示 CLI/ChatGPT 双入口说明
  ├── compatible version -> select                      └── 不写配置、不保存 Key
  └── exhausted
      ├── saw outdated   -> CodexVersionTooOld
      └── otherwise      -> CodexNotInstalled

[PLAN ★★★] running check
  ├── ChatGPT bundle -> pgrep ChatGPT
  └── other source   -> pgrep Codex

[PLAN ★★★] state serialization
  ├── ready
  ├── version_too_old
  └── not_found
```

目标覆盖：所有新增条件分支 100%；用户路径 3/3；错误路径 5/5。

## 生产失败模式

| 失败模式 | 处理 | 测试 | 用户看到 |
|---|---|---|---|
| PATH 中旧 CLI 抢先出现 | 继续寻找兼容候选 | Rust 单测 | 若后续兼容则正常进入；否则提示升级 |
| 候选 `--version` 卡死 | 3 秒后跳过 | Tokio paused-time/短超时测试 | 最终得到明确 not_found/too_old，不无限加载 |
| 候选非零退出但 stderr 含版本 | 不接受 | Rust 单测 | 不误报可用 |
| `~/.codex` 尚不存在 | 不影响安装检测，不创建目录 | Rust 单测 + 文件系统断言 | 正常进入 API Key 页 |
| ChatGPT 运行但内置 CLI 不兼容 | 返回 too_old | Rust + UI 单测 | 明确升级，不允许接入 |
| Tauri 状态丢失错误种类 | 显式状态字段 | Rust 序列化 + TS 单测 | 安装与升级提示不混淆 |
| Finder PATH 与终端不同 | 已知 bundle 路径兜底 | 真实 macOS 冒烟 | ChatGPT 用户不再误报 |

无“无测试 + 无错误处理 + 静默失败”的允许分支。

## 文件范围

预计最多 8 个文件，不新增类、服务或依赖：

1. `crates/codexhero-core/src/detector.rs`
2. `apps/desktop/src-tauri/src/lib.rs`
3. `apps/desktop/src/api/types.ts`
4. `apps/desktop/src/api/mock.ts`
5. `apps/desktop/src/App.tsx`
6. `apps/desktop/src/components/Screens.tsx`
7. `apps/desktop/src/App.test.tsx`
8. `tests/e2e/deepseek-flow.spec.ts`

若实现需要第 9 个生产文件或新依赖，先暂停并重新审查范围。

## 实施顺序与并行化

顺序实施，不建议并行 worktree。核心状态契约是前端和测试的共同依赖，拆成并行分支会增加合并冲突而没有速度收益。

```text
T1 检测契约 + T2 运行判断
              |
              v
T3 Tauri/TypeScript 状态契约
              |
              v
T4 页面交互
              |
              v
T5 Rust 测试 + T6 前端/E2E
              |
              v
T7 Finder 真实冒烟
```

## 验证命令

```bash
cargo +stable fmt --all -- --check
cargo +stable test -p codexhero-core --locked detector
cargo +stable test --locked --workspace --all-targets
cargo +stable clippy --locked --workspace --all-targets -- -D warnings
pnpm test:unit
pnpm test:e2e
pnpm typecheck
pnpm lint
pnpm build
pnpm tauri:build
```

执行时先跑目标测试，再跑全量门禁。`pnpm tauri:build` 成功不能替代 T7 的 Finder 真机验收。

## 验收标准

- [ ] ChatGPT 桌面端是唯一 Codex 来源时，macOS Finder 启动的 codexhero 能检测到版本 `>=0.144.0`。
- [ ] PATH 中独立 CLI 和独立 Codex App 的现有检测不回归。
- [ ] 旧/损坏/超时候选不会阻止后续兼容候选。
- [ ] `~/.codex` 不存在不再被判定为“Codex 未安装”。
- [ ] 检测不会创建目录、写配置或保存 API Key。
- [ ] UI 区分未找到与版本过低，且每个状态只有一个主要修复动作。
- [ ] ChatGPT 和 Codex 宿主运行状态判断符合所选 executable。
- [ ] Rust、Vitest、Playwright、typecheck、lint、build、clippy 全部通过。
- [ ] 真实 Finder 场景通过并保存脱敏测试记录。

## 停止条件

遇到以下任一情况，不得宣称修复完成：

- 只能在终端启动 codexhero 时检测成功，Finder 启动仍失败。
- 只能证明路径存在，不能证明 `--version` 成功且版本兼容。
- 检测会创建/修改 `~/.codex` 或触碰安全存储。
- 版本过低仍显示“未安装”。
- 一个损坏候选可让启动检测无限等待。
- macOS 通过但 Windows 独立 CLI 回归测试失败。

## 风险与后续

- ChatGPT 更新可能改变 bundle 内部路径。当前策略依赖一个本机已验证的稳定候选；若未来路径变化，应通过版本化真实安装证据更新候选清单，不做全盘搜索。
- Windows ChatGPT 桌面端的内置 Codex 路径尚未在真实 Windows 主机验证。它是单独的跨平台兼容门禁，不在本次 macOS 回归修复中猜测实现。
- 当前 `detector.rs` 草稿尚未验证，不能因为已出现 ChatGPT 路径就视为修复完成。

## Implementation Tasks

- [ ] **T1 (P1, human: ~2h / CC: ~20min)** — core detector — 完成有界候选发现、超时、退出码和版本选择
  - Surfaced by: Architecture / Code Quality — 安装与配置目录混淆，候选执行无超时
  - Files: `crates/codexhero-core/src/detector.rs`
  - Verify: `cargo +stable test -p codexhero-core --locked detector`
- [ ] **T2 (P1, human: ~1h / CC: ~15min)** — state contract — 保留 ready/not_found/version_too_old 语义
  - Surfaced by: Architecture — `Err(_)` 抹平失败种类
  - Files: `apps/desktop/src-tauri/src/lib.rs`, `apps/desktop/src/api/types.ts`
  - Verify: Rust desktop tests + `pnpm typecheck`
- [ ] **T3 (P2, human: ~1h / CC: ~15min)** — prerequisite UX — 更新三态文案和重新检测交互
  - Surfaced by: Code Quality — 当前页面把 CLI、App、版本错误都写成“未找到”
  - Files: `apps/desktop/src/App.tsx`, `apps/desktop/src/components/Screens.tsx`, `apps/desktop/src/api/mock.ts`
  - Verify: `pnpm test:unit && pnpm typecheck`
- [ ] **T4 (P1, human: ~3h / CC: ~30min)** — regression coverage — 锁定全部候选与用户分支
  - Surfaced by: Test Review — Finder PATH、无 codex_home、超时和版本状态未覆盖
  - Files: `crates/codexhero-core/src/detector.rs`, `apps/desktop/src/App.test.tsx`, `tests/e2e/deepseek-flow.spec.ts`
  - Verify: full Rust/Vitest/Playwright gates
- [ ] **T5 (P1, human: ~1h / CC: ~10min)** — macOS acceptance — Finder 真机检测 ChatGPT 内置 Codex
  - Surfaced by: Production failure mode — 测试环境 PATH 不能代表 Finder 环境
  - Files: no production file
  - Verify: packaged app manual smoke plus before/after config hash evidence

## GSTACK REVIEW REPORT

| Review | Trigger | Why | Runs | Status | Findings |
|--------|---------|-----|------|--------|----------|
| CEO Review | `/plan-ceo-review` | Scope & strategy | 0 | NOT RUN | 本次为已确定产品范围内的检测修复 |
| Codex Review | `/codex review` | Independent 2nd opinion | 0 | NOT RUN | 未请求外部声音 |
| Eng Review | `/plan-eng-review` | Architecture & tests (required) | 1 | CLEAR | 7 项问题均已折入计划，0 个未决，0 个静默失败分支 |
| Design Review | `/plan-design-review` | UI/UX gaps | 0 | NOT REQUIRED | 只调整既有前置页状态文案，不重构视觉系统 |
| DX Review | `/plan-devex-review` | Developer experience gaps | 0 | NOT REQUIRED | 不改变开发工具链 |

**VERDICT:** ENG CLEARED — 范围保持在 8 个文件内，可以按顺序实施；真实 Finder 验收是完成门禁。

NO UNRESOLVED DECISIONS
