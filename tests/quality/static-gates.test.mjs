import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";

function run(script, env = {}) {
  return spawnSync(process.execPath, [script], {
    cwd: process.cwd(),
    encoding: "utf8",
    env: { ...process.env, ...env },
  });
}

test("public Tauri command surface contains exactly five DeepSeek commands", () => {
  const result = run("scripts/check-command-surface.mjs");
  assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`);
});

test("production source excludes legacy and out-of-scope product surfaces", () => {
  const result = run("scripts/check-product-scope.mjs");
  assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`);
});

test("public source boundary rejects generated release assets even if force-added", () => {
  const sourceGate = readFileSync("scripts/check-source-release.mjs", "utf8");
  const sourceManifest = readFileSync("SOURCE_MANIFEST.md", "utf8");

  assert.match(sourceGate, /"release-assets\/"/);
  assert.match(sourceManifest, /`release-assets\/`/);
});

test("key leak scanner rejects missing ephemeral canary input", () => {
  const result = run("scripts/scan-key-leaks.mjs", { CODEXHERO_CANARY_KEY: "" });
  assert.equal(result.status, 2);
  assert.match(result.stderr, /must be an ephemeral value/);
});

test("custom title bar is allowed to close, minimize, and maximize the native window", () => {
  const capability = JSON.parse(
    readFileSync("apps/desktop/src-tauri/capabilities/default.json", "utf8"),
  );
  const permissions = new Set(capability.permissions);

  assert.equal(permissions.has("core:window:allow-close"), true);
  assert.equal(permissions.has("core:window:allow-minimize"), true);
  assert.equal(permissions.has("core:window:allow-toggle-maximize"), true);
});

test("manual real-release gate covers the v3 dual-model and official restore contract", () => {
  const script = readFileSync("scripts/manual-release-e2e.sh", "utf8");

  assert.match(script, /contract_version "deepseek-v3"/);
  assert.match(script, /DeepSeek-V4-Flash/);
  assert.match(script, /DeepSeek-V4-Pro/);
  assert.match(script, /prompt_pass_fail OFFICIAL_MODE/);
  assert.match(script, /prompt_pass_fail NO_LEAK/);
  assert.doesNotMatch(script, /v2 data-directory/);
  assert.ok(script.indexOf("umask 077") < script.indexOf('mkdir -p "$evidence_dir"'));
});

test("beta release workflow keeps publishing behind verification and normalizes all public installers", () => {
  const workflow = readFileSync(".github/workflows/release-beta.yml", "utf8");
  const assets = readFileSync("scripts/package-beta-release.mjs", "utf8");

  assert.match(workflow, /v\*-beta\.\*/);
  assert.match(workflow, /needs: verify/);
  assert.match(workflow, /needs: package/);
  assert.match(workflow, /gh release create/);
  assert.match(workflow, /--prerelease/);
  assert.match(workflow, /contents: write/);
  assert.match(workflow, /download-artifact@[0-9a-f]{40}/);
  assert.match(workflow, /pnpm test:security/);
  assert.match(workflow, /pnpm test:visual:ci/);
  assert.ok(
    workflow.indexOf("cargo fetch --locked")
      < workflow.indexOf("pnpm licenses:check"),
  );
  assert.ok(
    workflow.indexOf("pnpm exec playwright install --with-deps chromium")
      < workflow.indexOf("pnpm test:security"),
  );
  assert.ok(
    workflow.indexOf("node scripts/prepare-sidecar.mjs --target aarch64-apple-darwin")
      < workflow.indexOf("cargo test --locked --workspace --all-targets"),
  );
  assert.match(workflow, /--notes-file "\$RUNNER_TEMP\/release-notes\.md"/);
  assert.doesNotMatch(workflow, /--notes "/);
  assert.match(assets, /codexhero-\$\{version\}-macos-arm64\.dmg/);
  assert.match(assets, /codexhero-\$\{version\}-macos-x64\.dmg/);
  assert.match(assets, /codexhero-\$\{version\}-windows-x64-setup\.exe/);
  assert.match(assets, /SHA256SUMS\.txt/);
});

test("beta asset utility normalizes installers and writes deterministic checksums", async () => {
  const directory = await mkdtemp(path.join(tmpdir(), "codexhero-beta-assets-"));
  const input = path.join(directory, "input");
  const output = path.join(directory, "output");
  const version = "v0.1.0-beta.1";
  await mkdir(input);
  await writeFile(path.join(input, "codexhero_0.1.0_aarch64.dmg"), "arm64");

  const normalize = spawnSync(process.execPath, [
    "scripts/package-beta-release.mjs", "normalize", "--platform", "macos-arm64", "--version", version,
    "--bundle-directory", input, "--output-directory", output,
  ], { cwd: process.cwd(), encoding: "utf8" });
  assert.equal(normalize.status, 0, `${normalize.stdout}\n${normalize.stderr}`);
  assert.equal(
    await readFile(path.join(output, "codexhero-v0.1.0-beta.1-macos-arm64.dmg"), "utf8"),
    "arm64",
  );

  await writeFile(path.join(output, "codexhero-v0.1.0-beta.1-macos-x64.dmg"), "x64");
  await writeFile(path.join(output, "codexhero-v0.1.0-beta.1-windows-x64-setup.exe"), "windows");
  const checksums = spawnSync(process.execPath, [
    "scripts/package-beta-release.mjs", "checksums", "--version", version, "--directory", output,
  ], { cwd: process.cwd(), encoding: "utf8" });
  assert.equal(checksums.status, 0, `${checksums.stdout}\n${checksums.stderr}`);
  const sums = await readFile(path.join(output, "SHA256SUMS.txt"), "utf8");
  assert.match(sums, /codexhero-v0\.1\.0-beta\.1-macos-arm64\.dmg/);
  assert.match(sums, /codexhero-v0\.1\.0-beta\.1-macos-x64\.dmg/);
  assert.match(sums, /codexhero-v0\.1\.0-beta\.1-windows-x64-setup\.exe/);
  await rm(directory, { recursive: true, force: true });
});

test("beta release notes preserve literal installer filenames without shell evaluation", async () => {
  const directory = await mkdtemp(path.join(tmpdir(), "codexhero-beta-notes-"));
  const output = path.join(directory, "release-notes.md");
  const result = spawnSync(process.execPath, [
    "scripts/package-beta-release.mjs", "notes", "--version", "v0.1.0-beta.1",
    "--repository", "codexhero8/codexhero", "--output", output,
  ], { cwd: process.cwd(), encoding: "utf8" });
  assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`);
  const notes = await readFile(output, "utf8");
  assert.match(notes, /`codexhero-v0\.1\.0-beta\.1-macos-arm64\.dmg`/);
  assert.match(notes, /`codexhero-v0\.1\.0-beta\.1-macos-x64\.dmg`/);
  assert.match(notes, /`codexhero-v0\.1\.0-beta\.1-windows-x64-setup\.exe`/);
  assert.doesNotMatch(notes, /codexhero-v0\.1\.0-beta\.1-(?:macos-arm64|macos-x64)\.dmg[^`]/);
  await rm(directory, { recursive: true, force: true });
});
