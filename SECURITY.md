# Security policy

## Supported security contract

codexhero must store the DeepSeek API Key only in macOS Keychain or Windows Credential Manager. Codex obtains it through the bundled fixed-purpose `auth.command` helper. The helper writes only the Key to stdout on success; logs, stderr, diagnostics, configuration, snapshots, events, screenshots and application state must never contain it.

There is no plaintext, environment-file or encrypted-file fallback. If secure storage or the helper is unavailable, connection stops before configuration is changed and release is blocked.

On macOS, the design uses a file-based Keychain item ACL created with Security.framework `SecAccess`. The current desktop executable and the content-addressed fixed-purpose helper are the only trusted applications. The default `keyring` Apple backend is not used for this cross-process authorization boundary. Open-source and local builds do not require Developer ID: after the user allows the app through macOS Privacy & Security, helper trust is enforced with its exact path, SHA-256, private directory permissions, anti-link checks and self-test. Signing and notarization remain distribution conveniences, not functional gates.

The app manages only the DeepSeek provider/model/helper fields in the user-level Codex config plus its private model catalog, operation journal and baseline snapshot. It does not modify Codex `auth.json`, conversations, MCP, trust, sandbox, approval, notification, Agent or Skill settings.

Restore is backend-decided and all-or-nothing for codexhero-managed fields. When current managed values still match codexhero's write evidence, restore runs directly. When managed values changed externally, restore requires one explicit confirmation and preserves unmanaged configuration. An invalid snapshot, identity mismatch, CAS failure or unverifiable state blocks writes with `NeedsAttention`. The DeepSeek credential is deleted only after config and model-catalog verification succeeds; failures roll back or stop for attention and never report success. Empty provider parents are pruned so restore cannot leave `model_providers = { deepseek = { auth = {} } }`.

## Reporting a vulnerability

Report vulnerabilities privately to the repository owner. Do not open a public issue containing API Keys, complete Codex configuration, credential-helper output, operation journals, snapshots or sensitive local paths. Include a minimal redacted reproduction and the affected codexhero version.

## Required security verification

- Run the exact-canary leak scan across source-derived artifacts, logs, reports, traces and screenshots.
- Verify save/read/replace/delete and restart behavior on real macOS and Windows.
- On macOS, verify both an allowed unsigned local build and any signed distribution helper never prompt or hang when Codex invokes them, and fail closed after path or content replacement.
- Verify `auth.command` with real Codex on both platforms.
- Inject failures before, during and after all five transaction stages.
- Confirm invalid Key, quota, network, rate-limit and service failures leave configuration unchanged.
- Confirm damaged snapshots and rollback failures enter `NeedsAttention` and block further automatic writes.
- Confirm restore never silently overwrites external managed-field changes: unconfirmed restores perform zero writes, and confirmed restores preserve all unmanaged fields.

Any failure above is a release blocker.
