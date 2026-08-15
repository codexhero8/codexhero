import { spawnSync } from "node:child_process";

const pnpm = process.platform === "win32" ? "pnpm.cmd" : "pnpm";

function buildUnsignedPackage() {
  return spawnSync(pnpm, ["tauri:build"], {
    stdio: "inherit",
    shell: false,
  });
}

let result = buildUnsignedPackage();

if (result.status === 0) {
  process.exit(0);
}

if (process.platform !== "darwin") {
  process.exit(result.status ?? 1);
}

console.warn(
  "macOS unsigned package build failed once; retrying the same Tauri build exactly once. A second failure remains fatal.",
);
result = buildUnsignedPackage();
process.exit(result.status ?? 1);
