# macOS 原生客户端烟测 — 2026-08-13

## 测试对象

- DMG：`target/release/bundle/dmg/codexhero_0.1.0_aarch64.dmg`
- SHA-256：`8ba7e4cc5529a850f237d3b082b159452f6ac24bfb7b86c4014313d0fbd4bb9e`
- 应用标识：`com.codexhero.desktop`
- 构建性质：本地 ad-hoc 内测构建，不是签名/公证发布候选

## 原生页面烟测

通过 macOS Accessibility API 操作 DMG 内真实 `codexhero.app`，不是浏览器 mock：

- 启动窗口：`1280 × 821`，标题为 `codexhero`。
- DeepSeek 页：识别到标题“输入 API Key，直接使用 Codex”、Key 输入框、临时显示按钮和禁用的接入按钮。
- 连接状态页：点击侧栏入口后识别到“连接状态”“Codex 环境”“DeepSeek 接入”“配置保护”。
- 设置页：点击侧栏入口后识别到“设置”“Codex 环境”“安全与配置保护”“关于 codexhero”。
- 设置页“重新检测”：真实返回 `检测完成：Codex 0.147.0-alpha.6.5 可用。`

## 关闭回归

- 点击自定义红色“关闭窗口”按钮后：`processExists=false`、`windowCount=0`。
- 重新启动应用并发送 macOS `⌘W` 后：`processExists=false`。
- Tauri capability 静态门禁同时验证 `core:window:allow-close`、`allow-minimize`、`allow-toggle-maximize`。

## 自动化补充

- 前端单元：11/11 通过，包含红色关闭按钮、`⌘W`、Alt+F4 不拦截和脱敏失败提示。
- 浏览器动作 E2E：29/29 通过，覆盖三个侧栏入口、设置重检、Key 显隐、成功/已接入动作、恢复取消/确认、错误详情和冲突选择。
- 安全 E2E：29/29 通过；exact-canary 泄漏扫描 0 命中。

## 尚未执行

- macOS 应用菜单关闭、最小化、最大化。
- 签名/公证发布候选上的完整十页/状态原生 WebView 点击。
- Windows 原生窗口动作和页面点击。
- 真实 DeepSeek Key、真实 `auth.command` 与最小 Responses 请求。

因此本报告只证明本机 macOS 关闭回归与三页面原生烟测通过，不代表客户端已达到发布条件。
