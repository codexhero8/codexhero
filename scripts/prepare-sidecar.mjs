#!/usr/bin/env node
import { copyFile, lstat, mkdir, stat, unlink } from "node:fs/promises";
import { spawnSync } from "node:child_process";
import path from "node:path";

function readTarget() {
  const args = process.argv.slice(2);
  if (args.length === 0) return undefined;
  if (args.length !== 2 || args[0] !== "--target" || !/^[A-Za-z0-9_.-]+$/.test(args[1])) {
    console.error("Usage: node scripts/prepare-sidecar.mjs [--target <rust-target-triple>]");
    process.exit(2);
  }
  return args[1];
}

function capture(command, args) {
  const result = spawnSync(command, args, { cwd: process.cwd(), encoding: "utf8" });
  if (result.status !== 0) {
    process.stderr.write(result.stderr || result.stdout);
    process.exit(result.status ?? 1);
  }
  return result.stdout;
}

const requestedTarget = readTarget();
const version = capture("rustc", ["-vV"]);
const host = version.match(/^host:\s+(.+)$/m)?.[1]?.trim();
const target = requestedTarget ?? host;
if (!target || !/^[A-Za-z0-9_.-]+$/.test(target)) {
  console.error("SIDECAR_PREPARE_FAIL: unable to determine the Rust host triple");
  process.exit(1);
}

const buildArgs = ["build", "-p", "codexhero-auth-helper", "--release"];
if (requestedTarget) buildArgs.push("--target", target);
const build = spawnSync("cargo", buildArgs, {
  cwd: process.cwd(),
  stdio: "inherit",
});
if (build.status !== 0) process.exit(build.status ?? 1);

const extension = process.platform === "win32" ? ".exe" : "";
const sourceDirectory = requestedTarget ? `target/${target}/release` : "target/release";
const source = path.resolve(`${sourceDirectory}/codexhero-auth-helper${extension}`);
const destinationDirectory = path.resolve("apps/desktop/src-tauri/binaries");
const destination = path.join(destinationDirectory, `codexhero-auth-helper-${target}${extension}`);
if (!(await stat(source).catch(() => null))?.isFile()) {
  console.error(`SIDECAR_PREPARE_FAIL: helper binary was not produced at ${source}`);
  process.exit(1);
}
await mkdir(destinationDirectory, { recursive: true });
if (await lstat(destination).catch(() => null)) await unlink(destination);
await copyFile(source, destination);
console.log(`SIDECAR_PREPARE_PASS: ${path.relative(process.cwd(), destination)}`);
