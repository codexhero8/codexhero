import { spawnSync } from "node:child_process";

const result = spawnSync(
  "cargo",
  [
    "+stable",
    "test",
    "-p",
    "codexhero-desktop",
    "mock_runtime_backend_ipc_runs_five_commands_without_key_leak",
    "--",
    "--nocapture",
  ],
  { cwd: new URL("..", import.meta.url), stdio: "inherit" },
);

if (result.error) {
  throw result.error;
}
process.exit(result.status ?? 1);
