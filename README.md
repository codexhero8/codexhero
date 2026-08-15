# CodexHero

## 国内首个一键适配 DeepSeek 的 Codex 模型路由器

让 Codex 一键接入 DeepSeek：选择模型、输入 API Key、点击连接。Flash 与 Pro 随时一键切换，不再手动修改配置文件。

[下载 Mac（Apple Silicon）](https://github.com/codexhero8/codexhero/releases/download/v0.1.0-beta.1/codexhero-v0.1.0-beta.1-macos-arm64.dmg) · [下载 Mac（Intel）](https://github.com/codexhero8/codexhero/releases/download/v0.1.0-beta.1/codexhero-v0.1.0-beta.1-macos-x64.dmg) · [下载 Windows](https://github.com/codexhero8/codexhero/releases/download/v0.1.0-beta.1/codexhero-v0.1.0-beta.1-windows-x64-setup.exe) · [查看全部下载](https://github.com/codexhero8/codexhero/releases/tag/v0.1.0-beta.1)

## 为什么用 CodexHero

- 一键适配 DeepSeek：自动完成 Codex 所需配置，连接后直接开用。
- 一键切换模型：DeepSeek-V4-Flash 与 DeepSeek-V4-Pro 随时切换，当前实际模型清晰可见。
- 不动你的工作环境：不碰对话、MCP、项目 trust、沙箱、审批、Agents 或 Skills。
- Key 安全保存：API Key 只保存在 macOS Keychain 或 Windows Credential Manager，不写入配置、日志或前端状态文件。

## 三步开始

1. 选择 DeepSeek-V4-Flash 或 DeepSeek-V4-Pro，输入 DeepSeek API Key。
2. 点击“安全接入并打开 Codex”。
3. 在 Codex 中直接使用 DeepSeek；需要时回到 CodexHero，一键切换 Flash/Pro。

## 支持范围

- DeepSeek 官方 Codex Responses 接入：`https://api.deepseek.com/`
- 支持模型：`deepseek-v4-flash`、`deepseek-v4-pro`
- 支持 macOS 12+ 与 Windows 10/11 x64；要求 Codex `0.144.0` 或更高版本
- [DeepSeek Codex 官方接入文档](https://api-docs.deepseek.com/zh-cn/quick_start/agent_integrations/codex)

## 开发

```bash
pnpm install --frozen-lockfile
pnpm test
pnpm build
cargo test --workspace --all-targets
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
pnpm test:e2e
# 可选：设置 CODEXHERO_REAL_CODEX 后验证真实 Codex 读取隔离配置
pnpm test:real-codex-config
```

完整命令以根 `package.json` 为准。自动化能证明 helper 完整性、自检、回读、配置事务和 Codex 模型目录读取路径。macOS 本地/开源构建不以 Developer ID 作为功能门槛：用户通过系统“隐私与安全性”允许应用运行后，codexhero 仍以内容哈希、私有目录权限、防链接替换和自检保护 helper。真实 DeepSeek Key、真实 Codex 最小请求、Windows Credential Manager 和双平台安装包验收不能由模拟测试替代；Developer ID 签名与公证仍是免手动信任的正式分发要求。

## 安装

macOS：打开 DMG，将 CodexHero 拖入“应用程序”。Windows：运行安装程序即可。首次打开如遇系统保护提示，请按系统界面完成确认；安装范围为当前用户。

发布页提供 [SHA256SUMS.txt](https://github.com/codexhero8/codexhero/releases/download/v0.1.0-beta.1/SHA256SUMS.txt)，可用于核对下载文件。

## 许可证

codexhero 的原创代码采用 [GNU GPL v3.0 only](LICENSE)（`GPL-3.0-only`）。GPL 允许使用、修改和商业分发；当你分发本程序或其衍生版本时，必须依 GPLv3 提供相应源码并保留相同的自由。第三方材料仍按其各自的许可证提供，详见 [第三方许可说明](THIRD_PARTY_NOTICES.md)。

## 文档

- [产品文档](产品文档/README.md)
- [开发文档](开发文档/README.md)
- [安全策略](SECURITY.md)
- [源码复用政策](SOURCE_POLICY.md)
- [开源源码清单与排除项](SOURCE_MANIFEST.md)
- [第三方许可说明](THIRD_PARTY_NOTICES.md)
