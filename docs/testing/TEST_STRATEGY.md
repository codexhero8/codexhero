# DeepSeek v3 双模型测试与发布门禁

## 自动化层级

- 单元/属性测试：版本门禁、固定兼容清单、Secret 类型、错误映射、三方恢复、终态状态机与脱敏。生产 crate 的测试由实现模块就近维护。
- Rust 集成/故障注入：五阶段的前/中/后失败、配置/模型目录哈希、journal、快照、跨进程互斥、安全存储、独立 helper 回读与重启收敛。
- 浏览器 E2E：`tests/e2e/deepseek-flow.spec.ts` 覆盖空/无效 Key、五阶段、NeedsAttention、无 Key 回显、无冲突一键恢复、受管外部修改一次确认、取消零写入、三个侧栏入口、设置重新检测与旧功能缺席。
- 视觉：`tests/e2e/visual-states.spec.ts` 生成九张 v3 高保真核心状态，并覆盖错误、设置、Codex 前置检测、启动反馈、最低窗口和 200% 缩放；本地 `scripts/check-visual-verdict.mjs` 验证逐页结论、受审源码哈希和本轮截图哈希；CI 使用 `--source-lock-only`，不把不同操作系统的字体/浏览器 PNG 字节差异误判为产品回归；`scripts/score-visuals.py` 只提供非门禁像素代理。
- 静态安全：五命令精确清单、范围收敛扫描、构建/测试产物 exact-canary 扫描。
- 发布 E2E：真实 macOS/Windows、原生窗口关闭/最小化/最大化、全页面逐页点击、真实 DeepSeek Key、真实 Codex 与真实恢复，见 `scripts/manual-release-e2e.sh`。
- Tauri 后端 IPC：`pnpm test:tauri-mock-runtime` 使用 Tauri `MockRuntime` 直接调用生产五命令名，贯穿本地 Responses stub、真实配置事务、Codex 假可执行文件、恢复和动态 Key canary 泄漏断言。它验证 Rust 命令绑定与后端闭环，但不是原生 WebView 或安装包 E2E。
- 真实 Codex 配置读取：设置 `CODEXHERO_REAL_CODEX` 后运行 `pnpm test:real-codex-config`。测试只使用临时 `CODEX_HOME`，验证已安装 Codex 的最低版本以及它能读取 codexhero 生成的 DeepSeek provider/model 目录；不会读取或修改用户 `~/.codex`，也不会发起模型请求。

## 稳定测试契约

浏览器构建必须提供仅测试环境可用的 `e2eState` 状态注入，值为：

`default`、`connecting`、`success`、`connected`、`error`、`restore-conflict`（测试注入名，产品含义为受保护的一次确认）、`restore-progress`、`restore-success`。无冲突恢复必须覆盖“一次点击直接完成”；受管外部修改最多一次非技术化确认，任何状态都不得出现逐字段选择。

生产构建不得允许该参数伪造真实成功证据。测试注入只能由 Vite 开发/测试模式或显式 mock adapter 启用；默认生产 Tauri adapter 必须忽略它。Playwright 启动 Vite 开发服务器是为了启用该 adapter；`pnpm build` 仍作为独立门禁执行。

主要动作使用 `data-primary-action="true"` 或 `data-testid="primary-action"`。这些属性是自动化契约，不改变视觉。

## 命令

```bash
pnpm test
pnpm typecheck
pnpm lint
pnpm build
cargo test --workspace --all-targets
pnpm test:e2e
pnpm test:visual
pnpm test:security
pnpm tauri:build
node scripts/check-command-surface.mjs
node scripts/check-product-scope.mjs
CODEXHERO_CANARY_KEY='<ephemeral-canary>' node scripts/scan-key-leaks.mjs apps/desktop/dist target test-results playwright-report
pnpm test:visual:pixel-proxy
```

`pnpm tauri:build` 会先为当前 Rust host triple 构建并放置凭据 helper sidecar，再构建平台安装包；缺少或跨平台误用 helper 时必须失败。

CI 使用 `pnpm tauri:build:ci`：Windows 首次失败即终止；macOS 仅允许对同一未签名 Tauri 打包命令重试一次，以吸收 `.app` 已成功后无头 DMG helper 的偶发失败，第二次失败仍是硬门禁。

`CODEXHERO_CANARY_KEY` 只能是本次测试的临时值，不能写进仓库文件、shell history 或报告。像素代理依赖 Pillow；仓库保留九张用户提供的 v3 高保真资料，其中八张仍是当前产品状态的视觉事实源，已删除的恢复确认页只作为历史资料保留。生成图柔化、字体栅格和平台窗框会显著影响 RGB 代理，因此正式结论必须是逐页合同适配审查，且明确不声称严格像素 1:1。

## 停止规则

任一自动化失败、任一新版侧栏参考图验收失败、Key 扫描命中、任一平台窗口无法正常关闭、任一现行页面或按钮不可达、双平台 secure store/helper 未验证、真实 Codex 未完成最小 DeepSeek 请求，立即停止发布。`codex debug models` 只证明 Codex 读取模型目录，不等于真实认证推理。RGB-RMS 代理只用于定位间距与密度差异，不得推翻现行安全和恢复契约。
