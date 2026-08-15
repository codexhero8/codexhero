# codexhero

codexhero 是一个只做一件事的桌面客户端：选择 DeepSeek Flash 或 Pro，输入 API Key，一键接入 Codex；之后可安全切换模型或恢复接入前配置。

当前版本聚焦 DeepSeek 官方 Codex Responses 接入，不提供其他模型、插件保活、插件市场、Skill 市场、通用诊断或高级参数页面。

## 产品流程

1. 选择 DeepSeek-V4-Flash（默认）或 DeepSeek-V4-Pro，并输入 DeepSeek API Key。
2. 点击“安全接入并打开 Codex”。
3. codexhero 自动检测 macOS/Windows、Codex 安装和最低版本。
4. 验证 Key 后写入系统安全存储，并让独立凭据 helper 回读同一 Key；失败立即回滚。
5. 保护并原子更新用户级 Codex 配置，确认 Codex 读取官方模型目录后启动 Codex，并只展示真实成立的证据。
6. 用户可在 Flash/Pro 间安全切换、查看当前实际模型，或一键恢复接入前配置。仅当 codexhero 管理的配置在接入后被外部修改时，额外显示一次非技术化确认。

恢复由接入前快照驱动。无冲突时一次点击完成；存在受管外部修改时先保护当前状态，再在一次确认后恢复全部 codexhero 受管项。恢复不会修改 Codex `auth.json`、对话、MCP、项目 trust、沙箱、审批、Agents 或 Skills；配置与模型目录完整复核后才删除 DeepSeek Key。

API Key 不写入 `config.toml`、日志、诊断、环境持久化或前端状态文件。Codex 通过独立 `auth.command` helper 从 macOS Keychain 或 Windows Credential Manager 获取 Key。

## 技术栈

- Tauri 2
- React、TypeScript、Vite
- Rust workspace：`codexhero-core`、最小凭据 helper、隔离的 macOS Keychain ACL 适配，以及只封装 macOS/Windows 原子文件交换的 `codexhero-platform-fs`
- macOS、Windows；Linux 不支持

## 官方契约

- DeepSeek Codex：<https://api-docs.deepseek.com/zh-cn/quick_start/agent_integrations/codex>
- OpenAI Codex 配置参考：<https://learn.chatgpt.com/docs/config-file/config-reference>
- Base URL：`https://api.deepseek.com/`
- 默认模型：`deepseek-v4-flash`；可选模型：`deepseek-v4-pro`
- 协议：`responses`
- 最低 Codex：`0.144.0`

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

## 下载 Beta

首个公开测试版是 [CodexHero v0.1.0-beta.1](https://github.com/codexhero8/codexhero/releases/tag/v0.1.0-beta.1)。发布页提供下列未签名安装包：

- Apple Silicon Mac（macOS 12+）：`codexhero-v0.1.0-beta.1-macos-arm64.dmg`
- Intel Mac（macOS 12+）：`codexhero-v0.1.0-beta.1-macos-x64.dmg`
- Windows 10/11 x64：`codexhero-v0.1.0-beta.1-windows-x64-setup.exe`

macOS：打开 DMG 并将 codexhero 拖入“应用程序”；如 Gatekeeper 拦截，请在“隐私与安全性”中手动允许。Windows：如 SmartScreen 提示，请确认文件来自上述发布页后选择“更多信息 → 仍要运行”。安装包尚未签名；发布页同时提供 `SHA256SUMS.txt`，请在安装前核对哈希。

## 许可证

codexhero 的原创代码采用 [GNU GPL v3.0 only](LICENSE)（`GPL-3.0-only`）。GPL 允许使用、修改和商业分发；当你分发本程序或其衍生版本时，必须依 GPLv3 提供相应源码并保留相同的自由。第三方材料仍按其各自的许可证提供，详见 [第三方许可说明](THIRD_PARTY_NOTICES.md)。

## 文档

- [产品文档](产品文档/README.md)
- [开发文档](开发文档/README.md)
- [安全策略](SECURITY.md)
- [源码复用政策](SOURCE_POLICY.md)
- [开源源码清单与排除项](SOURCE_MANIFEST.md)
- [第三方许可说明](THIRD_PARTY_NOTICES.md)

## 当前状态

> DeepSeek 新版开发契约—当前实现状态以测试报告为准

尚未产生的真实双平台/真实 Key 证据必须标记为 `NOT_EXECUTED_HERE`；不得将编译、Mock、合同适配视觉分或未签名安装包描述为产品已发布或严格像素 1:1。
