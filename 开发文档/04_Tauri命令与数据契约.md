# 04 Tauri 命令与数据契约

> DeepSeek 新版开发契约—当前实现状态以测试报告为准

公开命令固定为：

- `get_deepseek_state()`：返回安装、兼容、接入、Key 存在性、漂移和阻断状态，不返回 Key。
- `connect_deepseek({ apiKey })`：执行完整接入，返回 operation ID、终态和脱敏证据；证据区分 `credentialHelperVerified`、`codexSpawned` 与尚未由本地事务证明的 `codexAuthUseVerified`。
- `open_codex()`：只启动 Codex，不改配置。
- `preview_restore()`：只读返回 `mode`、`requiresConfirmation`、`configurationProtected` 与变化类别摘要；不返回字段值、路径或三方差异。
- `restore_deepseek({ confirmExternalChange })`：恢复固定的全部 codexhero 受管项并重读验证；无受管外部修改时为 `false`，受管外部修改必须由一次确认传入 `true`。

事件 `deepseek://operation-progress` 包含 `operationId`、接入五阶段或恢复四阶段之一、`status` 与脱敏说明。恢复阶段为 `protect_current_configuration`、`restore_original_configuration`、`verify_restore`、`remove_deepseek_credential`。

错误统一含 `code`、`message`、`configurationImpact`、`recommendedAction`、`diagnosticId`。不得暴露任意文件写、通用 provider 或诊断命令。

`codexAuthUseVerified = false` 表示当前自动事务没有冒充一次真实 Codex 模型请求。发布验收必须在真实安装包上另行证明 Codex 实际通过 `auth.command` 完成 DeepSeek Responses 请求。
