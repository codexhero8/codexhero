# ADR-001：macOS 凭据 helper 的开源构建信任边界

> DeepSeek 新版开发契约—当前实现状态以测试报告为准

- 状态：`Superseded on 2026-08-14`
- 日期：2026-08-13

## 背景

产品要求桌面应用把 DeepSeek API Key 保存到 macOS Keychain，Codex 再通过独立 `auth.command` helper 无提示读取。旧范围曾把签名留到后续版本。

实机 canary 证明：普通 `keyring 3.6.3` Keychain 项可以写入/删除，但独立 helper 读取需要明确的 file-based Keychain `SecAccess` ACL。旧决策把 Developer ID 当作功能前置条件，阻断了正常的开源本地构建，因此由本决策取代。

Apple 官方文档说明，file-based Keychain 可以通过 `SecAccess`/`SecTrustedApplication` 明确信任应用，可信列表用于避免确认对话框；同时，可信关系依赖实际代码身份和发布布局。

## 决策

1. macOS 不使用 `keyring` 默认 Apple 后端作为 app→helper 授权边界。
2. 使用隔离的 Security.framework file-based Keychain 适配，在创建/更新凭据时同时信任当前 app 与稳定 helper 路径。
3. 开源/本地构建不要求 Developer ID；用户允许应用运行后，以 helper 的完整 SHA-256、内容寻址路径、私有权限、防链接替换和自检作为执行门禁。
4. 本地安装包必须通过无提示保存、读取、替换、删除、重启和 Codex `auth.command` 测试；如提供签名分发包，再独立验证签名与公证路径。
5. 任一读取弹窗、挂起、完整性失效或 stdout 污染均停止接入；不回退到明文或文件存储。

## 后果

- 源码构建与用户明确允许的未签名 DMG 可以进入真实功能验收。
- Developer ID 与公证只改善免手动信任的正式分发体验，不控制产品功能。
- 自动升级仍不在 MVP 范围。
- Security.framework FFI/unsafe 被限制在 `crates/codexhero-macos-keychain`，业务 core 继续 `forbid(unsafe_code)`。

## 依据

- [TN3137: On Mac keychain APIs and implementations](https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains)
- [SecAccessCreate](https://developer.apple.com/documentation/security/secaccesscreate%28_%3A_%3A_%3A%29)
- [kSecAttrAccess](https://developer.apple.com/documentation/security/ksecattraccess)
- [SecTrustedApplication](https://developer.apple.com/documentation/security/sectrustedapplication)
