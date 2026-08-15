#!/usr/bin/env bash
set -euo pipefail

umask 077

if [[ $# -ne 2 ]]; then
  echo "usage: $0 <macos|windows> <evidence-directory>" >&2
  exit 2
fi

platform="$1"
evidence_dir="$2"
case "$platform" in macos|windows) ;; *) echo "platform must be macos or windows" >&2; exit 2 ;; esac

mkdir -p "$evidence_dir"
chmod 700 "$evidence_dir"
report="$evidence_dir/${platform}-real-release-e2e.txt"

record() {
  printf '%s=%s\n' "$1" "$2" >> "$report"
}

file_hash() {
  local path="$1"
  if [[ ! -f "$path" ]]; then
    printf 'absent'
    return
  fi
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$path" | awk '{print $1}'
  elif command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$path" | awk '{print $1}'
  else
    printf 'hash-tool-unavailable'
  fi
}

prompt_pass_fail() {
  local id="$1" message="$2" answer
  printf '%s [pass/fail]: ' "$message" >&2
  read -r answer
  case "$answer" in pass|fail) printf '%s=%s\n' "$id" "$answer" >> "$report" ;; *) echo "answer must be pass or fail" >&2; exit 2 ;; esac
}

: > "$report"
chmod 600 "$report"
record contract_version "deepseek-v3"
record platform "$platform"
record executed_at_utc "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  record source_commit "$(git rev-parse HEAD)"
else
  record source_commit "not-recorded"
fi
record config_before_sha256 "$(file_hash "${CODEX_HOME:-$HOME/.codex}/config.toml")"

echo "Do not paste the DeepSeek API Key into this terminal. Enter it only in the codexhero app." >&2
echo "Complete each step in the installed app, then answer only pass or fail." >&2

prompt_pass_fail CLIENT_TRUST "The installed open-source build was explicitly allowed by the OS and opened without disabling global security"
prompt_pass_fail DETECTION "Codex CLI, Codex App, or the ChatGPT desktop client was detected with a compatible version"
prompt_pass_fail WINDOW_ACTIONS "Native red close, keyboard close, minimize, maximize, and maximize-restore all worked"
prompt_pass_fail PAGE_NAVIGATION "DeepSeek, connection status, and settings pages all opened and returned correctly"
prompt_pass_fail SETTINGS_REDETECT "Settings re-detected Codex without changing configuration or saving a Key"
prompt_pass_fail FLASH_CONNECT "A real DeepSeek Key connected to DeepSeek-V4-Flash without mocks"
prompt_pass_fail FLASH_REQUEST "After Codex restarted, one new message completed through Flash"
prompt_pass_fail PRO_SWITCH "Switching to DeepSeek-V4-Pro reused the saved Key and preserved Flash on any failed attempt"
prompt_pass_fail PRO_REQUEST "After Codex restarted, one new message completed through Pro"
prompt_pass_fail SWITCH_BACK_FLASH "Switching back to Flash succeeded and connection status showed Flash as the actual model"
prompt_pass_fail KEY_REPLACE "Replacing the Key preserved the selected model; an invalid replacement retained the old Key"
prompt_pass_fail CONNECTION_STATE "Connection status matched the model Codex actually read and showed a fresh verification time"
prompt_pass_fail SECURE_STORE "Secure store save, read, replace, restart-read, and delete passed"
prompt_pass_fail AUTH_COMMAND "Codex auth.command returned the Key on stdout only, with no stderr, prompt, hang, or log leak"
prompt_pass_fail REOPEN "After full app and Codex exit/reopen, another DeepSeek request completed"
prompt_pass_fail RESTORE_PREVIEW "Restore preview listed only codexhero-managed fields and required explicit choices for conflicts"
prompt_pass_fail RESTORE "Restore completed and the pre-DeepSeek managed configuration matched the expected result"
prompt_pass_fail OFFICIAL_MODE "After restore and Codex restart, the original official provider/model and login mode worked"
prompt_pass_fail NO_LEAK "No API Key appeared in config.toml, reports, logs, screenshots, diagnostics, or process arguments"
prompt_pass_fail REINSTALL "Uninstall/reinstall preserved the v3 data-directory and recovery contract"

if [[ "$platform" == "windows" ]]; then
  prompt_pass_fail WINDOWS_DPAPI "CurrentUser DPAPI snapshot roundtrip and ciphertext canary passed"
  prompt_pass_fail WINDOWS_CREDENTIALS "Credential Manager helper save/read/replace/delete passed"
  prompt_pass_fail WINDOWS_NSIS "NSIS current-user install, launch, uninstall, and reinstall passed"
fi

record config_after_restore_sha256 "$(file_hash "${CODEX_HOME:-$HOME/.codex}/config.toml")"

if grep -q '=fail$' "$report"; then
  printf 'release_status=BLOCKED\n' >> "$report"
  echo "Release BLOCKED; evidence saved to $report" >&2
  exit 1
fi
printf 'release_status=PASS\n' >> "$report"
echo "Manual real-environment gate passed; evidence saved to $report"
