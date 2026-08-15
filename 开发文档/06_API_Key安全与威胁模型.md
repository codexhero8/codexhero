# 06 API Key 安全与威胁模型

> DeepSeek 新版开发契约—当前实现状态以测试报告为准

## 主要威胁

- Key 进入 TOML、日志、事件、截图、崩溃报告或前端持久化。
- helper 路径被 shell 注入、替换或指向不稳定位置。
- macOS 桌面进程写入的 Keychain 项不能被 Codex 启动的独立 helper 无提示读取。
- OS 安全存储失败后错误回退到文件。
- 恢复时提前删除 Key，导致配置仍依赖 helper 但凭据丢失。

## 控制

- Key 类型不实现明文 `Debug`，使用后清零；命令错误统一脱敏。
- macOS file-based Keychain/Windows Credential Manager 是唯一生产存储；失败即停止。
- macOS 不使用 `keyring 3.6.3` 的默认 Apple 后端作为最终方案。该后端不能为独立 helper 设置 item-level ACL。新版通过 Security.framework `SecAccess`，在创建凭据时明确授权当前应用与内容寻址的稳定 helper 路径。
- helper 不接受任意参数，只读固定 service/account，stdout 只输出 token。
- 配置使用 argv 数组语义和稳定绝对路径，不通过 shell 拼接。
- 开源/本地构建不要求代码签名；用户允许应用运行后，复制的 helper 必须通过完整 SHA-256、路径、权限和自检校验。系统读取弹窗或读取挂起仍视为失败。
- helper 使用完整 SHA-256 内容寻址的不可变用户数据路径；macOS 与 Windows 都以 helper 内容、稳定路径和防替换校验为本地信任根。候选复制、校验或清理任一步失败都停止操作。
- Key 写入安全存储后，桌面端必须实际启动独立 helper 回读；stdout 必须逐字节等于内存 Key，stderr 被丢弃，缓冲立即清零。10 秒内没有完成即回滚，不写 Codex 配置。
- Key 替换前把旧 Key 写入同等级安全存储的回滚账户；操作提交后删除回滚副本，崩溃恢复则先恢复旧 Key。
- 恢复配置重读验证成功后才删除 Key。
- 发布门禁对配置、日志、快照、构建产物和截图做泄漏扫描。
- journal 拒绝符号链接/reparse point；Unix 目录/文件为 `0700/0600`，Windows 快照正文使用 CurrentUser DPAPI 保护并在真实 Windows 验证。

## 版本与官方依据

截至 2026-08-13，macOS 采用 Apple 官方区分的 file-based Keychain ACL 路径：

- [TN3137: On Mac keychain APIs and implementations](https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains)
- [SecAccessCreate](https://developer.apple.com/documentation/security/secaccesscreate%28_%3A_%3A_%3A%29)：可信应用列表可在不触发确认对话框的情况下访问受限操作
- [kSecAttrAccess](https://developer.apple.com/documentation/security/ksecattraccess)：`SecAccess` 仅用于 macOS 非 data-protection、非同步 Keychain 项
- [SecTrustedApplication](https://developer.apple.com/documentation/security/sectrustedapplication)

这些 API 属于已弃用但仍由 Apple 文档定义的 file-based Keychain 模型。必须用用户明确允许的本地构建做实机回归；如提供签名分发包，还要单独验证签名版本。文档或编译通过不能替代运行证据。

## 当前验证状态

- 非敏感 canary 的写入与删除：已验证。
- 未签名 helper：通过内容哈希、稳定路径、防链接替换和自检后允许运行，不再以 Developer ID 作为功能门禁。
- 当前机器 Developer ID 身份：0 个；不阻断开源/本地构建。
- 独立 helper 回读一致性已进入接入事务并有失败回滚测试；真实无提示读取、替换、重启仍需在用户允许的 macOS 安装包中验证。
- Windows DPAPI、Credential Manager 与 helper 回读的真机测试已编码，当前 macOS 主机不能代替执行。
