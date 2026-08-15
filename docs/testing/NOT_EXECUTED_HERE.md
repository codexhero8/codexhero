# NOT EXECUTED HERE — 发布验收缺口

记录日期：2026-08-14；执行环境：当前 macOS 开发机。

以下门禁需要真实平台或凭据，不能由本机模拟结果替代，因此当前状态均为 `NOT_EXECUTED_HERE`：

| 门禁 | 当前状态 | 完成所需证据 |
| --- | --- | --- |
| 真实 DeepSeek Responses | NOT_EXECUTED_HERE | 真实 Key 的脱敏成功/错误分类报告；Key 不进入报告 |
| 真实 Codex 读取 DeepSeek | PARTIAL_REAL_CONFIG_PASS | ChatGPT 官方桌面客户端内置 Codex `0.148.0-alpha.9` 已使用隔离 `CODEX_HOME` 读取生成的 provider/model 目录；仍缺真实 `auth.command` 和最小 DeepSeek 请求结果 |
| macOS Keychain + auth.command | NOT_EXECUTED_HERE | 本地/开源构建不再强制 Developer ID；需在用户通过 macOS“隐私与安全性”允许的真实安装包中，完成保存、读取、替换、删除、重启、stdout-only 验证 |
| Windows Credential Manager + auth.command + DPAPI | NOT_EXECUTED_HERE | 真实 Windows 执行 helper 回读、替换/删除、CurrentUser DPAPI snapshot roundtrip/canary |
| Windows NSIS 安装包 | NOT_EXECUTED_HERE | Windows 构建日志、安装/启动记录、产物 SHA-256 |
| macOS 可选签名/公证分发 | OPTIONAL_NOT_EXECUTED | 当前 DMG 为未签名开源/本地构建，需用户手动允许；如未来提供免手动信任版本，再完成 Developer ID、公证与 Gatekeeper 验证 |
| 真实恢复闭环 | NOT_EXECUTED_HERE | 接入前后哈希/字段 diff、恢复后 Codex 可用证据 |
| macOS/Windows 原生窗口动作 | MACOS_CUSTOM_ACTIONS_PASS | v3 安装包的红色关闭、`⌘W`、最小化、最大化及最大化还原均在真实窗口通过；仍缺 Windows 动作记录和 macOS 应用菜单路径 |
| v3 全页面逐页点击 | PARTIAL_REAL_PASS | 浏览器 E2E 已覆盖 Flash/Pro 接入与切换、连接状态、设置、恢复及全部可见动作；真实 v3 WebView 已覆盖三侧栏页、Flash/Pro 选择和主按钮文案，接入后/恢复状态仍需真实 Key 才能原生到达 |

本轮 v3 原生烟测证据见 `docs/testing/NATIVE_MACOS_SMOKE_2026-08-14.md`。v3 九张核心高保真与五个补充状态已重新截图、逐页评审并锁定源码和截图哈希，合同适配视觉验收为 14/14、综合 96.1；该结论明确不是严格像素 1:1，也不能替代真实 DeepSeek 请求。当前机器 `security find-identity -v -p codesigning` 返回 `0 valid identities found`，所以无法完成无需用户手动信任的 Developer ID 发布候选验证；这不阻断用户明确允许的本地/开源构建。上表真实 DeepSeek、Keychain、恢复和 Windows 证据补齐前，只能报告“本地 v3 实现与 macOS 原生烟测通过”，不能报告“真实 DeepSeek 全流程或双平台发布完成”。真实双平台流程使用 `bash scripts/manual-release-e2e.sh <platform> <evidence-directory>`，其输出不得含 API Key、完整配置或敏感路径。

Windows 静态补充证据：`codexhero-platform-fs` 已通过
`x86_64-pc-windows-msvc` 目标的 `cargo check`。完整 Core、helper 与 Desktop 在当前
macOS 主机跨编译时被 `ring` 所需 Windows SDK C 头文件 `assert.h` 缺失阻断；该结果
既不是源码失败，也不能替代真实 Windows 编译和运行。
