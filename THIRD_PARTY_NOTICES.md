# Third-party notices

codexhero 的原创源代码按根目录 [`LICENSE`](LICENSE) 中的 GNU General Public License v3.0 only (`GPL-3.0-only`) 发布。项目依赖的 Rust crates、npm packages、Tauri、React、Vite 和 Playwright 仍分别受其作者声明的许可证约束；本文件不替代这些上游许可证。

生产依赖清单生成到 [`THIRD_PARTY_LICENSES.md`](THIRD_PARTY_LICENSES.md)，随安装包分发的原始许可证与 NOTICE 文本生成到 [`THIRD_PARTY_LICENSE_TEXTS.md`](THIRD_PARTY_LICENSE_TEXTS.md)。更新锁文件后必须重新生成并人工复核：

```bash
pnpm licenses:generate
pnpm licenses:check
```

以上命令会从锁文件解析出的生产依赖源码树收集许可证元数据和原始文本；它们不会替项目判断许可证兼容性。未签名安装包发布时必须明确标注为开源/社区构建并说明系统手动信任步骤；签名和公证不是源码开放或本地运行的前置条件。

## OpenAI Codex model catalog material

`crates/codexhero-core/resources/models.json` contains a modified two-model catalog distributed by the DeepSeek integration flow. Its catalog schema and instruction-template content are adapted from OpenAI Codex's public `codex-rs/models-manager/models.json`.

- Upstream project: <https://github.com/openai/codex>
- Upstream file: <https://github.com/openai/codex/blob/main/codex-rs/models-manager/models.json>
- License: Apache License 2.0
- Notice: OpenAI Codex, Copyright 2025 OpenAI
- Local modifications: the catalog is limited to DeepSeek models and carries DeepSeek-specific names, capabilities and compatibility fields.

The complete Apache License 2.0 terms are reproduced in `THIRD_PARTY_LICENSE_TEXTS.md` (the generated `LICENSE-APACHE` blocks). The project-level GPL-3.0-only license does not relicense this third-party material.
