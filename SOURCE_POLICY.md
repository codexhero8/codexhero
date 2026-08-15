# Source policy

## Allowed inputs

- Current DeepSeek-only product and engineering contracts
- Eight approved high-fidelity UI reference images
- Official DeepSeek and OpenAI Codex documentation
- OpenAI Codex Apache-2.0 material only when provenance, modification and required notices are recorded
- Newly authored code and tests
- 旧版底层能力的只读审计结果，以及通过新版测试重新证明的小段算法/平台适配移植

## Forbidden inputs

- 旧版页面、路由、命令层、多模型、插件、代理、中转、诊断和产品架构
- 未经逐段审计、改名、去耦与新版测试证明的整文件复制
- 旧应用身份、bundle id、service 名、数据目录或内部状态迁移
- Secrets, API keys, credentials, local caches, or build artifacts

## Reuse gate

允许移植的内容必须同时满足：

1. 映射到一条 DeepSeek v2 验收用例。
2. 不修改 Codex `auth.json` 或无关配置。
3. 不提供明文/加密文件 Key 回退；OS 安全存储失败即停止。
4. 在 `codexhero-core` 内重新命名、去耦并新增测试。
5. 通过代码审查和本地 release gate。

候选仓库必须保持独立可审查、可开源。

## Third-party source provenance

`crates/codexhero-core/resources/models.json` is a modified two-model catalog distributed by the DeepSeek integration flow. Its Codex catalog schema and instruction-template content are adapted from OpenAI Codex's public `codex-rs/models-manager/models.json`. OpenAI Codex is Apache-2.0 licensed; the required attribution and license location are recorded in `THIRD_PARTY_NOTICES.md`. This file is not claimed as original codexhero source.
