# Open-source source manifest

This document defines the source boundary for the first public codexhero DeepSeek v3 commit. The authoritative machine check is:

```bash
node scripts/check-source-release.mjs
```

The check evaluates tracked files plus non-ignored untracked files, matching the candidate set that `git add -A` can stage. It does not assert that product tests pass; build, test, formatting and Clippy remain separate gates.

## Included source families

- Root Rust, pnpm, TypeScript and Tauri manifests and both lock files.
- `.github/workflows/**`, with every external action pinned to a full commit SHA.
- `apps/desktop/**` source, Tauri configuration, capabilities and desktop bundle icons.
- `crates/**` Rust source and the reviewed DeepSeek model catalog.
- `scripts/**` and `tests/**`, including twelve paired v3 visual references; nine are active and the three superseded restore references are retained as historical design evidence.
- Product and engineering documentation, plus twelve byte-identical product reference images with the same active-versus-historical boundary.
- Root GPL-3.0-only license, security/source policies, and generated third-party dependency license inventory.

`crates/codexhero-core/resources/models.json` is third-party-derived source material, not an original codexhero file. Its OpenAI Codex Apache-2.0 provenance, modification statement and notice are recorded in `SOURCE_POLICY.md` and `THIRD_PARTY_NOTICES.md`.

## Exact exclusions

The following paths must remain ignored and unstaged:

- `node_modules/`, nested `node_modules/`, `target/`, `dist/`, `test-results/`, `playwright-report/`, `release-evidence/`, `release-assets/`
- `.env`, `.env.*` except `.env.example`, logs and macOS `.DS_Store`
- `apps/desktop/src-tauri/binaries/codexhero-auth-helper-*` compiled sidecars
- `apps/desktop/src-tauri/gen/schemas/` generated Tauri schemas
- `apps/desktop/src-tauri/icons/android/` and `apps/desktop/src-tauri/icons/ios/` because this product supports desktop macOS and Windows only
- `产品文档/assets/candidates/` unapproved design candidates
- `docs/testing/LOCAL_TEST_REPORT_*.md` machine-local, time-sensitive build reports and artifact hashes

Compiled installers, executables, archives, object files, symbol bundles, private keys/certificates, symlinks and unexpected large files are rejected by the source check even if an ignore rule is accidentally removed.

## Reproducibility boundary

- pnpm is pinned by `packageManager`; JavaScript dependency resolution is pinned by `pnpm-lock.yaml` and verified with `pnpm install --frozen-lockfile`.
- Rust is pinned by `rust-toolchain.toml`; crate resolution is pinned by `Cargo.lock`, and CI uses `--locked`.
- GitHub Actions are pinned to full commit SHAs. Node is pinned to 22.23.2 and pnpm to 10.15.0.
- GitHub-hosted runner images, Apple/Windows packaging tools, system WebViews, code signing, notarization and network-fetched platform prerequisites are outside bit-for-bit reproducibility. Unsigned bundles may be published as clearly labeled open-source/community builds with manual OS trust instructions; signing and notarization are optional distribution metadata, not source-build requirements.
