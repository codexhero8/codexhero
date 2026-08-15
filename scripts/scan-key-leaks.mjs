#!/usr/bin/env node
import { lstat, readFile, readdir } from "node:fs/promises";
import path from "node:path";

const key = process.env.CODEXHERO_CANARY_KEY;
if (!key || key.length < 16) {
  console.error("KEY_LEAK_SCAN_FAIL: CODEXHERO_CANARY_KEY must be an ephemeral value of at least 16 characters");
  process.exit(2);
}

const roots = process.argv.slice(2);
if (roots.length === 0) roots.push("apps/desktop/dist", "target", "test-results", "playwright-report");
const needle = Buffer.from(key);
const ignoredNames = new Set([".git", "node_modules"]);
const hits = [];

async function walk(item) {
  const absolute = path.resolve(item);
  const stat = await lstat(absolute).catch(() => null);
  if (!stat) return;
  if (stat.isSymbolicLink()) return;
  if (stat.isDirectory()) {
    if (ignoredNames.has(path.basename(absolute))) return;
    for (const child of await readdir(absolute)) await walk(path.join(absolute, child));
    return;
  }
  if (!stat.isFile()) return;
  const body = await readFile(absolute);
  if (body.includes(needle)) hits.push(path.relative(process.cwd(), absolute));
}

for (const root of roots) await walk(root);
if (hits.length) {
  console.error(`KEY_LEAK_SCAN_FAIL: exact canary found in ${hits.length} file(s):\n${hits.join("\n")}`);
  process.exit(1);
}
console.log(`KEY_LEAK_SCAN_PASS: 0 exact canary matches across ${roots.join(", ")}`);
