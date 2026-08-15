# 05 Codex 配置与兼容清单

> DeepSeek 新版开发契约—当前实现状态以测试报告为准

2026-08-13 固定基线：

- `base_url = "https://api.deepseek.com/"`
- `wire_api = "responses"`
- 默认 `deepseek-v4-flash`；用户可显式切换 `deepseek-v4-pro`
- 最低 Codex `0.144.0`
- `preferred_auth_method = "apikey"`
- `forced_login_method = "api"`
- `model_reasoning_effort = "high"`
- 完整官方模型目录同时包含 `deepseek-v4-flash`、`deepseek-v4-pro` 及全部元数据。
- 2026-08-13 已与 DeepSeek 官方一键脚本 `1.1.0` 中的 `models.json` 做逐字节核对；内置目录 SHA-256 为 `b459a6e438d6a9939d01fd0dbb4693f165ed732bc8e4fd58d7145d9d94bd49a4`。兼容清单变更必须显式更新脚本版本、核对日期与哈希。

只写用户级 `~/.codex/config.toml`。使用 `[model_providers.deepseek.auth] command`；不得与 `env_key`、`experimental_bearer_token`、`requires_openai_auth` 并存。发布前重新核对 [DeepSeek Codex 文档](https://api-docs.deepseek.com/zh-cn/quick_start/agent_integrations/codex) 与 [OpenAI 配置参考](https://learn.chatgpt.com/docs/config-file/config-reference)。

DeepSeek 官方脚本会清除可遮蔽目标 provider 或覆盖模型目录的顶层设置。codexhero 将其中的 `profile`、`oss_provider`、`openai_base_url` 及模型元数据覆盖项纳入受管字段：接入时移除，恢复时进入三方比较；MCP、项目信任、沙箱、审批、通知、Agents、Skills 与未选中的 `profiles.*` 内容保持不变。

模型切换只改变受管 `model` 字段，模型目录、provider 与 `auth.command` 保持一致。切换事务必须先记录目标模型并复核 Codex 读取结果；失败时恢复切换前模型，不要求用户重新输入已安全保存的 Key。
