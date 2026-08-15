# Development

codexhero DeepSeek v2 is a clean-room Tauri 2 + React/TypeScript application. It supports macOS and Windows only and exposes one product capability: connect DeepSeek to Codex, then safely restore the pre-connection managed configuration.

## Prerequisites

- Node.js 22.23.2
- pnpm 10.15.0
- Rust 1.96.0 with `rustfmt` and `clippy` (pinned by `rust-toolchain.toml`)
- Tauri 2 platform prerequisites
- Codex `>=0.144.0` for real integration verification

## Verify a change

```bash
pnpm install --frozen-lockfile
node scripts/check-source-release.mjs
pnpm test
pnpm typecheck
pnpm lint
pnpm build
cargo test --workspace --all-targets
pnpm test:e2e
pnpm test:visual
pnpm test:security
pnpm tauri:build
node scripts/check-command-surface.mjs
node scripts/check-product-scope.mjs
```

`check-source-release.mjs` evaluates the exact tracked-plus-untracked, non-ignored candidate set that `git add -A` could stage. It rejects generated/mobile-only assets, compiled executables, local reports, symlinks, common credential formats, absolute developer paths, mutable GitHub Action refs, and an unexpected screenshot manifest. See `SOURCE_MANIFEST.md` for the committed/excluded boundary.

`pnpm tauri:build` first compiles `codexhero-auth-helper` and copies it to Tauri's target-triple sidecar name; do not hand-copy or rename a helper from another platform.

CI uses `pnpm tauri:build:ci`. It keeps Windows failures fatal immediately and retries the same macOS unsigned package build once because Tauri's headless DMG helper can fail transiently after the `.app` bundle succeeds. The second failure remains fatal, so this retry does not turn packaging into a soft gate.

Run the exact-canary scanner after tests and builds using a fresh, ephemeral value that never appears in source:

```bash
CODEXHERO_CANARY_KEY='<fresh-ephemeral-value>' node scripts/scan-key-leaks.mjs apps/desktop/dist target test-results playwright-report
```

Generate the eight fixed-state screenshots and verify the source-locked Visual Ralph verdict:

```bash
pnpm test:visual
```

The reviewed verdict is stored in `docs/testing/visual-ralph-verdict.json` and is invalidated when a reviewed visual source or reviewed local screenshot changes. CI runs `pnpm test:visual:ci`: it captures all ten states and verifies the reviewed source lock, but does not compare PNG byte hashes across operating-system rasterizers. For secondary, non-gating RGB-RMS evidence, run `pnpm test:visual:pixel-proxy`; the proxy is not a Visual Ralph score and must not override security, recovery, or accessibility requirements.

## Real release verification

Build success and mock API tests do not prove that Codex reads DeepSeek. Run the checklist on both real platforms:

```bash
bash scripts/manual-release-e2e.sh macos ./release-evidence
bash scripts/manual-release-e2e.sh windows ./release-evidence
```

Never paste a DeepSeek API Key into the terminal or a report. Enter it only in the app. See `docs/testing/NOT_EXECUTED_HERE.md` for evidence that remains outstanding in this workspace.
