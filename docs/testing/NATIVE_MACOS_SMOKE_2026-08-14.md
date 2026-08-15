# macOS 原生客户端烟测 — 2026-08-14

## 测试对象

- DMG：`target/release/bundle/dmg/codexhero_0.1.0_aarch64.dmg`
- DMG SHA-256：`e61a4c49bcfef729d251fdac790809afb8e6ef7a1fcdd5db13aceced88a42bad`
- 安装位置：`/Applications/codexhero.app`
- 已安装二进制 SHA-256：`326379d8761ce07de41bf7ba932f3e144f2222c6c11610655fac17caf172c90d`
- 已安装凭据 helper SHA-256：`7754768689712e6e756dd4412a47ee42525c049993f96c5039685e8a4cecfe64`
- 应用标识：`com.codexhero.desktop`
- 源码基线提交：`652162a`；本报告同时覆盖尚未提交的首次接入目录修复
- 构建性质：本地 ad-hoc 开源测试构建，不是签名/公证发布候选

已安装二进制与 DMG 内二进制 SHA-256 完全一致。旧客户端保留在
`/Applications/codexhero.previous-config-fix-20260814.app`，没有被不可恢复地删除。

安装包内的 `Contents/MacOS/codexhero-auth-helper` 已执行自检：退出码为 `1`、
stdout 为 `0` 字节、stderr 为固定值 `CH_AUTH_ARGS`，符合拒绝额外参数且不输出
凭据的契约。本地开源构建不会因缺少 Developer ID 被功能逻辑主动拒绝。

## 真实 Codex 检测与配置读取

通过 macOS Accessibility API 读取真实 Tauri WebView：

- 从 `/Applications/ChatGPT.app/Contents/Resources/codex` 识别 ChatGPT 官方桌面客户端内置 Codex。
- 连接状态页显示 Codex 版本 `0.148.0-alpha.9`，官方客户端状态为“已检测”。
- 设置页执行“重新检测 Codex 环境”后返回“检测完成：Codex 0.148.0-alpha.9 可用”。
- 使用真实内置 Codex 可执行文件运行隔离配置测试：
  `real_codex_reads_codexhero_deepseek_catalog_from_isolated_home` 通过。
- 检测与隔离配置验证没有写入用户真实 DeepSeek Key，也没有修改现有用户配置。

## 原生页面与模型交互

以下动作在 `/Applications/codexhero.app` 的真实原生窗口中执行，不是浏览器 mock：

- 窗口标题为 `codexhero`，初始尺寸为 `1280 × 820`。
- DeepSeek 首页、连接状态、设置三个侧栏入口均可点击，目标页面标题均进入辅助功能树。
- 首页同时显示 `DeepSeek-V4-Flash` 与 `DeepSeek-V4-Pro`。
- 选择 Pro 后单选状态为选中，主按钮变为“安全接入 Pro 并打开 Codex”。
- 切回 Flash 后单选状态为选中，主按钮恢复为“安全接入 Flash 并打开 Codex”。
- 连接状态页明确显示“当前实际模型”；未接入时显示“尚未接入”，没有伪造 DeepSeek 已连接状态。
- 1280 × 820 首页采用 820px 居中操作列，主内容左右留白一致；模型选择、Key 输入、主动作、准备状态和两项安全说明均在首屏可见。

## 首次接入失败回归

真实 Key 接入曾在 `apply_and_verify` 阶段失败，脱敏错误为
`Unknown · 无法安全访问 Codex 配置`。操作日志证明配置写入尚未开始，凭据补偿完成，
终态为 `RolledBack`。

根因是首次接入时应用数据目录中的 DeepSeek 模型目录尚不存在，而配置事务在创建目录前
先对父目录执行 `canonicalize`，因此把正常的首次运行错误映射为 `Unknown`。修复后事务会先
校验路径组件，再安全创建缺失的用户配置目录和模型目录，最后捕获目录身份并进入原子写入。

同时修正 `RolledBack` 的前端映射：完整补偿后的错误返回
`configurationChanged=false`；只有 `NeedsAttention` 才声明当前配置可能仍受影响。

- 回归测试 `first_apply_creates_missing_config_and_models_directories` 通过。
- 回归测试 `rolled_back_error_reports_current_configuration_as_safe` 通过。
- 修正版 DMG 已覆盖安装并从 `/Applications/codexhero.app` 启动。
- 重启后原生窗口回到模型与 Key 首页，Flash/Pro 双模型、Key 输入框和主动作均可访问。
- 失败补偿已清除本次输入的 Key；客户端没有回显或自动重试真实凭据。

## 原生窗口动作

- 自定义最小化按钮：`AXMinimized=true`。
- 自定义最大化按钮：窗口由 `1280 × 820` 变为 `1710 × 1009`。
- 再次点击最大化按钮：窗口恢复为 `1280 × 820`。
- 自定义红色关闭按钮：进程退出。
- 重新打开后按 `⌘W`：进程退出。

## 自动化证据

- 前端单元：24/24 通过。
- 浏览器动作 E2E：40/40 通过。
- v3 视觉结构：16/16 通过；合同适配高保真 14/14，综合 96.1，明确不声称像素 1:1。
- 安全 E2E：40/40 通过；exact-canary 泄漏扫描 0 命中。
- Tauri MockRuntime 五命令 IPC：1/1 通过。
- Rust workspace：core 52、desktop 12、macOS Keychain 2、platform-fs 2，全部通过；严格 Clippy 通过。

## 尚未执行

- 真实 DeepSeek API Key、真实 `auth.command` 与最小 Responses 请求。
- 真实接入后的 Flash/Pro 切换、替换 Key 和恢复接入前配置。
- Windows Credential Manager、DPAPI、NSIS 安装包和原生页面/窗口动作。
- Developer ID 签名、公证与免手动信任分发。

本报告证明 v3 在当前 macOS 机器上的原生启动、ChatGPT 内置 Codex 检测、三页面导航、
双模型选择和窗口动作通过；不把缺少真实 Key 的结果描述为真实 DeepSeek 接入完成。
