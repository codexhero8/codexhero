# codexhero 智能一键恢复与小白化 UI/UX 改良计划

## 目标结果

把当前“逐字段判断并选择恢复”的开发者式流程，收敛成普通用户可以像使用杀毒软件一样完成的安全恢复：

1. 用户点击一次“恢复接入前配置”。
2. codexhero 自动验证接入快照、当前配置和模型目录。
3. 没有受管配置冲突时直接恢复，不增加确认页。
4. 只有模型、认证方式或 DeepSeek 受管项在接入后被外部修改时，显示一次非技术化安全确认；用户不需要逐字段选择。
5. 恢复前自动保护当前状态；写入失败自动回滚；无法证明安全时进入 `NeedsAttention`，不继续写入。
6. 恢复成功后，接入前模型与认证方式配置恢复，DeepSeek provider、模型目录引用和安全存储 Key 被清理；ChatGPT 登录文件、对话、MCP、项目、审批、Agents 与 Skills 不被修改。

## 当前证据与问题边界

- 接入前快照已经保存完整 `config.toml` / 模型目录字节、存在性和 SHA-256，可作为恢复事实源：`crates/codexhero-core/src/domain.rs:221-230`、`crates/codexhero-core/src/config.rs:610-635`。
- 恢复执行前已经创建受保护的 rollback snapshot，并写入独立恢复操作日志：`crates/codexhero-core/src/service.rs:1110-1152`、`crates/codexhero-core/src/journal.rs:102-126`。
- 当前恢复使用 CAS、目录身份校验和写后复核，不能退化成普通文件覆盖：`crates/codexhero-core/src/config.rs:1010-1129`。
- 空父表残留已经由递归清理处理；后续必须保留该回归，避免再次产生 `model_providers = { deepseek = { auth = {} } }`：`crates/codexhero-core/src/config.rs:529-573`。
- 当前前端在有冲突时暴露字段、当前值和单选项：`apps/desktop/src/components/Screens.tsx:332-360`；这与“小白一个主动作”的新目标冲突。
- 当前 `RestorePreview` / `restore_deepseek` 仍以字段列表和 `fieldIds` 为公开契约：`apps/desktop/src/api/types.ts:64-106`、`apps/desktop/src-tauri/src/lib.rs:698-778`。
- 产品约束要求 React/TypeScript/Vite/Tauri 2、复用现有 CSS、不新增 UI 框架、公共 Tauri 命令仍为五个：`DESIGN.md:91-97`。

## 范围

### 包含

- 智能判定“直接恢复 / 需要一次安全确认 / 禁止自动恢复”。
- 保留一个恢复入口和一个主动作，不再显示逐字段配置选择。
- 恢复过程页、外部修改确认页、恢复成功页的正式实现与视觉基准。
- 接入前快照、恢复前 rollback snapshot、原子 CAS、崩溃恢复、Key 删除顺序和错误收敛的回归加固。
- Rust、Tauri MockRuntime、前端单元、浏览器 E2E、安全泄漏、视觉、macOS/Windows 构建与真实恢复验收。
- 更新设计、接口、恢复、安全与测试文档，使文档和 UI 采用同一术语。

### 不包含

- 不新增模型供应商、插件市场、诊断中心或通用备份管理器。
- 不新增第六个 Tauri 命令；继续复用 `preview_restore` 与 `restore_deepseek`。
- 不修改 Codex `auth.json`、对话数据、MCP、项目 trust、沙箱、审批、Agents 或 Skills。
- 不把整个当前 `config.toml` 无条件替换为旧文件；有接入后修改时必须保留非受管字段。
- 不向用户展示本地路径、TOML 字段名、provider/helper、哈希或三方差异表。
- 本轮不实现“恢复完成后再次撤销恢复”的产品入口；恢复前快照只用于事务失败/崩溃时的自动回滚。因此 UI 不得承诺“恢复完成后仍可撤销”。

## 关键决策

### 恢复模式

后端将预览结果归类为以下三种用户可理解的模式：

1. `direct`：当前受管字段仍等于 codexhero 写入值，或变化只发生在非受管字段。用户第一次点击后直接恢复。
2. `confirm_external_change`：接入后，模型、认证方式、DeepSeek provider 或专用模型目录发生外部修改。先显示一次安全确认；确认后恢复全部 codexhero 受管项，保留非受管项。
3. `blocked`：快照、日志、目录身份或当前配置不可验证。禁止写入并进入 `NeedsAttention`。

### 文件策略

- 无漂移且当前文件哈希与 codexhero 写后哈希一致时，可走完整快照的 byte-exact 原子恢复，以获得最强验证证据。
- 有非受管漂移时，继续基于当前文档做受管字段恢复，并复用 `remove_path_and_prune_empty_parents` 清除空 DeepSeek 父表；不得覆盖非受管字段。
- 有受管漂移时，必须先持久化并校验恢复前 rollback snapshot，再在用户一次确认后覆盖全部受管项。
- `models.json` 按接入前快照恢复；若接入前不存在，则原子删除 codexhero 专用模型目录文件。
- 配置和模型目录复核成功后，才删除系统安全存储中的 DeepSeek Key；Key 删除失败不得显示成功。

### UI 文案真实性

- 成功页写“接入前模型与认证方式配置已恢复”，不写“重新登录成功”。codexhero 从未修改 `auth.json`，因此应说明“ChatGPT 登录状态始终未被修改”。
- “对话、MCP、项目、审批、Agents 与 Skills 保持不变”只能在测试证明这些范围未被写入后展示。
- 恢复失败必须说明配置影响：未修改、已自动回滚或需要处理；每种状态只给一个主要下一步。

## 实施步骤

### 1. 锁定恢复 UX 合同与视觉基准

- 将本轮三张草图作为待落库输入，按现有 v3 命名体系生成正式基准：
  - 外部修改安全确认：`产品文档/assets/codexhero-v3-06-restore-protected-confirm.png`
  - 恢复过程：`产品文档/assets/codexhero-v3-07-restore-progress.png`
  - 恢复成功：`产品文档/assets/codexhero-v3-08-restore-success-one-click.png`
- 同步复制到 `tests/visual/reference/`，并更新 `产品文档/README.md` 与 `DESIGN.md`。
- 正式文案修正：删除草图中“恢复完成后仍可撤销”的承诺；替换为“出现问题会自动回滚，当前设置不会丢失”。
- 删除逐字段恢复的视觉合同，保留 `NeedsAttention` 作为不可自动恢复时的错误变体。

**验收：** 每个恢复状态最多一个主动作；页面中不出现字段路径、helper、provider、哈希或逐字段 radio。

### 2. 将恢复预览改为后端决策、前端展示摘要

- 在 `crates/codexhero-core/src/domain.rs` 为恢复预览增加明确的模式枚举、是否需要确认、检测到的变化类别和可执行性；字段级差异保留在 core 内部用于决策与测试，不直接传给 UI。
- 在 `crates/codexhero-core/src/config.rs` 同时比较：
  - 当前文件哈希与接入写后哈希；
  - 当前受管字段与接入写入值/接入前值；
  - 当前专用模型目录哈希。
- 在 `apps/desktop/src-tauri/src/lib.rs` 和 `apps/desktop/src/api/types.ts` 把公开 DTO 收敛为 `mode`、`requiresConfirmation`、`configurationProtected` 和脱敏摘要。
- 保留命令名和命令数量；`restore_deepseek` 改为接受“是否确认覆盖受管外部修改”的布尔意图，不再接受 UI 拼装的字段 ID 列表。

**验收：** 前端无法选择部分字段；所有恢复范围由后端固定受管字段清单决定；五命令静态门禁仍通过。

### 3. 实现智能一键恢复事务

- 在 `ConfigTransaction` 增加两条内部计划路径：
  - `exact_snapshot`：仅在当前 config/models 哈希与接入写后证据完全一致时执行 byte-exact 原子恢复。
  - `managed_merge`：在当前文档上恢复全部受管字段和接入前模型目录，同时保留非受管配置。
- `RestoreDeepSeek` 继续在写入前创建并校验 rollback snapshot；受管冲突未被确认时返回安全的“需要确认”结果，不写配置、不删 Key。
- 扩展恢复操作日志记录所选模式、确认状态和资源终态，旧记录使用保守默认值，无法证明时进入 `NeedsAttention`。
- 恢复顺序固定为：保护当前状态 → 恢复 config → 恢复/删除专用模型目录 → 完整复核 → 删除 Key → 记录终态。
- 保持 CAS、原子删除、目录身份、防符号链接/reparse、崩溃恢复和 key-deletion tombstone 机制。

**验收：**

- 无漂移恢复后的 config/models 与接入前快照哈希完全一致。
- 只有非受管漂移时，DeepSeek 受管项恢复，非受管字段逐字保留。
- 有受管漂移且未确认时零写入；确认后恢复受管项并保留非受管项。
- 任一阶段失败只收敛为 `RolledBack` 或 `NeedsAttention`，不留下空 DeepSeek provider，也不提前删除 Key。

### 4. 让恢复进度来自真实后端阶段

- 复用 `deepseek://operation-progress`，为恢复增加可区分的阶段：
  - `protect_current_configuration`
  - `restore_original_configuration`
  - `remove_deepseek_credential`
  - `verify_restore`
- `RestoreDeepSeek::execute` 接受与接入流程一致的进度回调；每个阶段发送 started/completed，失败发送 failed。
- 前端根据操作类型渲染连接五阶段或恢复四阶段，不使用纯定时动画伪造进度。

**验收：** aria-live 只报告真实后端阶段；重复点击被进程内锁、跨进程锁和 UI busy 状态三层阻止。

### 5. 重构恢复页面与交互

- `apps/desktop/src/App.tsx`：
  - `direct` 预览后立即执行恢复；
  - `confirm_external_change` 路由到一次确认页；
  - `blocked` 路由到 `NeedsAttention`；
  - 恢复期间锁定侧栏和所有恢复入口，并保持焦点/aria-live。
- `apps/desktop/src/components/Screens.tsx`：
  - 用 `RestoreProtectedConfirmScreen` 替换 `RestoreConflictScreen`；
  - 新增真实四阶段恢复过程状态；
  - 成功页只展示已经由结果证明的模型、认证配置、DeepSeek 清理和不受影响项。
- `apps/desktop/src/styles.css`：按已确认安全工具视觉语言完成桌面、1080×720、200% 缩放和 reduced-motion 适配。
- `apps/desktop/src/api/mock.ts`：更新测试状态，移除逐字段冲突 mock，新增 direct / protected-confirm / restore-progress / restore-success。

**验收：**

- 正常用户从“已接入”到“恢复成功”只点击一次。
- 受管外部修改用户只需一次确认，不需要理解配置字段。
- 键盘可完成全部动作；页面切换聚焦标题；200% 缩放下主动作可见；状态不只靠颜色表达。

### 6. 以回归测试锁定安全与小白流程

- Rust `config.rs` / `service.rs` 测试：
  - exact snapshot 哈希恢复；
  - 非受管漂移保留；
  - 受管漂移未确认零写入；
  - 受管漂移确认后安全恢复；
  - config/models 中途失败自动回滚；
  - 快照损坏和目录身份变化进入 `NeedsAttention`；
  - Key 只在完整复核后删除；
  - 空 `model_providers.deepseek.auth` 与空 `model_providers` 根表不残留；
  - `auth.json`、MCP/trust/sandbox 等非受管资源没有写操作。
- Tauri MockRuntime：用生产五命令完成 preview → direct restore，以及 preview → confirmation → restore 两条闭环；动态 canary Key 在 IPC、日志、错误和产物中零命中。
- React/Vitest：一次点击、一次确认、busy 防重、焦点归还、失败影响文案、成功证据条件渲染。
- Playwright：删除逐字段 radio 用例，新增小白完整点击、返回/取消、窗口关闭、最低窗口、200% 缩放、reduced motion。
- Visual Ralph：为三张新恢复基准重新截图、复审、更新源码/截图哈希；继续声明“合同适配高保真”，不宣称严格像素 1:1。

### 7. 更新文档并执行发布门禁

- 更新 `DESIGN.md`、`README.md`、`SECURITY.md`、`开发文档/03_状态机与操作日志.md`、`04_Tauri命令与数据契约.md`、`07_配置恢复与冲突处理.md`、`08_测试计划与双平台验收.md`、`docs/testing/TEST_STRATEGY.md`。
- 明确两类快照：接入前快照是恢复事实源；恢复前 rollback snapshot 只用于本次事务失败/崩溃自动补偿，不是通用备份产品。
- 更新 `SOURCE_MANIFEST.md`、视觉 verdict 和测试报告，保持当前未执行证据边界。
- 在真实 macOS 与 Windows 上分别验证：接入 DeepSeek → 产生非受管配置变化 → 一键恢复 → 重启 ChatGPT/Codex → 使用官方账号模型发送最小消息；检查 DeepSeek Key 已删除、登录状态未被修改、非受管配置仍在。

## 验收标准

### 产品体验

- 首页、已接入页和成功页都只有一个明确主动作。
- 正常恢复只需一次点击；受管外部修改最多增加一次确认。
- 用户界面不出现 TOML 字段、路径、provider、helper、哈希或逐字段恢复选择。
- 成功页不把“配置已恢复”夸大为“真实官方请求已验证”；真实请求需在重开的 ChatGPT/Codex 中用最小消息确认。

### 配置与安全

- 接入前不存在 `model_providers` 时，恢复后不残留 `model_providers = { deepseek = { auth = {} } }` 或任何空父表。
- 原有 `auth.json`、对话、MCP、trust、sandbox、审批、Agents、Skills 不被修改。
- 有非受管漂移时不丢失；有受管漂移时未确认不写入。
- Key 不进入配置、日志、诊断、IPC 返回、截图或测试产物；仅在完整恢复复核后删除。
- 快照损坏、CAS 失败、外部竞态或补偿失败时停止自动操作并进入 `NeedsAttention`。

### 自动化与构建

以下命令全部通过，且输出不包含真实 Key：

```bash
cargo +stable fmt --all -- --check
cargo +stable test --locked --workspace --all-targets
cargo +stable clippy --locked --workspace --all-targets -- -D warnings
pnpm test
pnpm typecheck
pnpm lint
pnpm build
pnpm test:e2e
pnpm test:tauri-mock-runtime
pnpm test:security
pnpm test:visual
node scripts/check-command-surface.mjs
node scripts/check-product-scope.mjs
pnpm tauri:build
```

真实 Windows runner 还需通过 unsigned Tauri/NSIS 构建、Credential Manager/DPAPI/原子恢复测试；macOS 需通过 Finder 启动、系统隐私授权、Keychain/helper 和真实恢复闭环。

## 风险与缓解

| 风险 | 影响 | 缓解 |
| --- | --- | --- |
| 盲目整文件恢复覆盖接入后新增配置 | MCP/trust/sandbox 等设置丢失 | 只在写后哈希完全一致时 byte-exact；否则受管字段 merge |
| 简化 UI 后静默覆盖受管外部修改 | 用户失去明确控制 | 受管漂移必须一次确认；未确认零写入 |
| UI 显示“已恢复”但 Key 删除失败 | 安全承诺不成立 | Key 删除属于成功门禁，失败转 `NeedsAttention` |
| 恢复进度只是前端动画 | 误导用户 | 进度来自后端事务阶段事件 |
| 新文案承诺可撤销但没有入口 | 产品失信 | 本轮删除该文案；只承诺失败自动回滚 |
| 视觉更新导致旧 hash 门禁失败 | CI 阻塞 | 新截图经审查后更新 verdict 与受审源码/截图哈希 |
| Windows 文件竞态行为与 macOS 不同 | 恢复可靠性不足 | Windows 真机执行 ReplaceFileW/reparse/DPAPI 故障注入门禁 |

## 停止规则

以下任一条件成立时停止交付，不得显示恢复成功：

- 接入前快照、恢复前 rollback snapshot 或操作日志无法验证。
- 无法证明非受管配置被保留。
- 恢复后仍存在 DeepSeek provider/helper/model catalog 残留或空父表。
- 配置/models 未完成写后复核，或 Key 删除时序无法证明。
- 任一自动化门禁失败、Key 扫描命中或五命令契约被扩张。
- 缺少真实 macOS 或 Windows 恢复闭环证据时，不得宣称“双平台完全可用”。

## 执行交接

- 推荐确认后使用 `$ultragoal` 作为持久执行入口，按“核心事务 → Tauri 契约 → 前端/视觉 → 自动化 → 真实平台验证”顺序推进。
- 若采用多代理，建议文件所有权：
  - core lane：`crates/codexhero-core/src/{domain,config,service,journal}.rs`
  - desktop bridge lane：`apps/desktop/src-tauri/src/lib.rs`、`tests/tauri/`
  - frontend lane：`apps/desktop/src/**`、`tests/e2e/**`、视觉资产
  - verifier lane：跨层测试、Key 泄漏、真实 macOS/Windows 证据与最终审查
- `$autoresearch-goal` 仅在需要重新核验 DeepSeek/OpenAI 官方配置行为时使用；本计划的主工作不是研究任务。
- `$performance-goal` 仅在后续定义可复现的恢复/启动延迟指标后使用；本计划没有性能优化目标。

## 未决问题

无阻断性未决问题。默认按“正常一次点击、受管外部修改一次确认、无用户可见撤销入口”的保守方案执行。
