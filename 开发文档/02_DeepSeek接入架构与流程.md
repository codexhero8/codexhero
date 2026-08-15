# 02 DeepSeek 接入架构与流程

> DeepSeek 新版开发契约—当前实现状态以测试报告为准

唯一写入口是 `ConnectDeepSeek`：

1. `detect_environment`：检测平台、Codex、版本、运行状态和配置权限。
2. `protect_configuration`：建立 operation journal 与可验证快照。
3. `validate_api_key`：用内存 Key 请求 DeepSeek Responses，分类 401、额度、429、网络、5xx 和模型异常。
4. `apply_and_verify`：部署并验证签名/哈希固定的 helper；Key 写入 OS 安全存储；由独立 helper 在 10 秒内无参数回读并与内存 Key 比对；通过后才原子更新受管字段/模型目录并重读复核。
5. `open_codex`：用 `codex debug models` 记录 Codex 已读取官方模型目录的 provider/model 证据，随后启动 Codex 并提交 `Committed`。

失败必须补偿并进入 `RolledBack`；无法证明恢复时进入 `NeedsAttention`。第二次接入会保留第一次接入前的原始恢复基线，并另外创建“本次替换前”的回滚快照；替换失败或崩溃必须恢复旧配置和旧 Key。

同一时刻只允许一个写事务。Tauri 进程内锁负责快速拒绝，用户数据目录中的 `create_new` owner lock 负责跨进程互斥；损坏、符号链接/reparse point 或归属不明的锁进入 `NeedsAttention`。发现 `terminal = null` 的未完成 operation 时，新的接入必须被拒绝；应用重新读取状态时先根据阶段、凭据阶段、写入前后双文件哈希和回滚快照收敛该 operation，再允许新写入。

当前 `Committed` 的自动证据边界是：DeepSeek Responses Key 验证成功、独立 helper 回读同一 Key、Codex 读取模型目录成功、Codex 启动命令成功。它不等于 Codex 已完成一次真实 DeepSeek 推理；真实 Codex 最小请求仍是双平台发布门禁。

Key 验证不是离线格式检查：客户端会向 DeepSeek `/responses` 发出一次最小真实请求（`max_output_tokens = 1`）。该请求只用于验证凭据和服务可用性，不写入操作日志，但可能产生极少量 API 用量；产品界面和用户文档必须如实提示。
