# 真实 Codex 配置读取冒烟证据 — 2026-08-13

> DeepSeek 新版开发契约—当前实现状态以测试报告为准

本机已安装 Codex：`codex-cli 0.147.0-alpha.6.5`，高于产品最低版本 `0.144.0`。

执行命令：

```bash
CODEXHERO_REAL_CODEX=/Applications/ChatGPT.app/Contents/Resources/codex pnpm test:real-codex-config
```

结果：`1 passed, 0 failed`。

该测试创建隔离的临时 `CODEX_HOME`，用生产 `ConfigTransaction` 写入 DeepSeek provider、Responses 协议、认证 helper 引用和模型目录，再调用真实 Codex `debug models`。真实 Codex 成功读取 `deepseek-v4-flash` 与 `deepseek-v4-pro`，且测试结束后临时目录自动清理；它不会读取或修改用户 `~/.codex`。

这条证据只证明真实 Codex 能解析 codexhero 生成的配置并加载 DeepSeek 模型目录。它没有执行认证 helper，也没有发起真实 DeepSeek Responses 请求，因此不能替代签名 helper、真实 Key、重开和恢复发布验收。
