# codexhero 0.1.0 — DeepSeek 双模型 v3 开源候选

这是 codexhero 的 DeepSeek-only 桌面客户端源码候选。它把 DeepSeek 官方 Codex
接入流程产品化为可验证、可恢复的 macOS/Windows 控制面，不包含旧版多模型市场、
插件保活或通用 Provider 管理器。

## 本版功能

- 首次接入默认选择 `DeepSeek-V4-Flash`，可显式选择 `DeepSeek-V4-Pro`。
- 已接入后可复用安全存储中的 Key 切换模型，切换失败保留原模型和原 Key。
- 替换 API Key 时保留当前已验证模型；失败自动恢复旧 Key。
- 连接状态页显示 Codex 实际读取到的当前模型、最近复核时间和配置保护状态。
- 恢复接入前配置时同时恢复原模型/provider/auth 语义；外部冲突必须逐项确认。
- 支持独立 Codex CLI、Codex App 及 ChatGPT 官方桌面客户端内置 Codex 检测。
- 前端只暴露五个 Tauri 命令：状态、接入/切换、打开 Codex、恢复预览、恢复执行。

## 本地验证摘要

- 前端单元测试：24/24。
- 浏览器动作 E2E：40/40。
- 安全 E2E：40/40；动态 Key canary 泄漏扫描 0 命中。
- v3 视觉结构：16/16；合同适配高保真 14/14，综合 96.1，不声称像素 1:1。
- Rust workspace：Core 51、Desktop 11、macOS Keychain 2、platform-fs 2，全部通过。
- Tauri MockRuntime 五命令 IPC：1/1。
- macOS DMG 构建通过；真实 v3 WebView 的三页面导航、Flash/Pro 选择、最小化、
  最大化/还原、红色关闭和 `⌘W` 均通过。
- ChatGPT 官方桌面客户端内置 Codex `0.148.0-alpha.9` 检测与隔离配置读取通过。

详细证据见：

- `docs/testing/NATIVE_MACOS_SMOKE_2026-08-14.md`
- `docs/testing/TEST_STRATEGY.md`
- `docs/testing/NOT_EXECUTED_HERE.md`

## 构建

```bash
pnpm install --frozen-lockfile
pnpm test
cargo +stable test --locked --workspace --all-targets
pnpm tauri:build
```

macOS 未签名开源构建需要用户在“隐私与安全性”中明确允许；codexhero 不会因为缺少
Developer ID 而自行拒绝经过完整性校验和自检的本地 helper。正式签名/公证仍可作为
未来降低安装摩擦的可选分发能力。

## 尚未作为发布事实声明

- 未在本仓库证据中包含真实 DeepSeek Key 或真实请求内容。
- 真实 DeepSeek 接入、Flash/Pro 请求、Key 替换和官方配置恢复仍需用户本机验收。
- Windows Credential Manager、DPAPI、NSIS 和原生 UI 必须在真实 Windows 主机验收。
- 本源码候选不等于已签名、公证或已发布的双平台正式版本。

任何 API Key、完整用户配置、Keychain/Credential Manager 内容和本机敏感路径都不应
进入 Issue、日志、截图或发布附件。
