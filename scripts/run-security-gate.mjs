#!/usr/bin/env node
import { randomBytes } from "node:crypto";
import { spawnSync } from "node:child_process";

const canary = `codexhero-security-canary-${randomBytes(24).toString("hex")}`;
const environment = {
  ...process.env,
  CODEXHERO_E2E_CANARY_KEY: canary,
  CODEXHERO_CANARY_KEY: canary,
};

function run(command, args) {
  const result = spawnSync(command, args, {
    cwd: process.cwd(),
    env: environment,
    stdio: "inherit",
  });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}

run("pnpm", ["exec", "playwright", "test", "--config=playwright.config.ts", "tests/e2e/deepseek-flow.spec.ts"]);
run(process.execPath, [
  "scripts/scan-key-leaks.mjs",
  "apps/desktop/dist",
  "target",
  "test-results",
  "playwright-report",
]);
