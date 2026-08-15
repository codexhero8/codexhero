#!/usr/bin/env node
import { readFile, readdir } from "node:fs/promises";
import path from "node:path";

const expected = new Set([
  "get_deepseek_state",
  "connect_deepseek",
  "open_codex",
  "preview_restore",
  "restore_deepseek",
]);

async function filesUnder(root) {
  const found = [];
  async function walk(dir) {
    for (const entry of await readdir(dir, { withFileTypes: true }).catch(() => [])) {
      const file = path.join(dir, entry.name);
      if (entry.isDirectory()) await walk(file);
      else if (entry.isFile() && file.endsWith(".rs")) found.push(file);
    }
  }
  await walk(root);
  return found;
}

const roots = ["apps/desktop/src-tauri/src", "src-tauri/src", "crates"].map((item) => path.resolve(item));
const rustFiles = (await Promise.all(roots.map(filesUnder))).flat();
if (rustFiles.length === 0) {
  console.error("COMMAND_SURFACE_FAIL: no Rust source files found");
  process.exit(1);
}

const commandNames = new Set();
const handlerNames = new Set();
for (const file of rustFiles) {
  const text = await readFile(file, "utf8");
  const commandPattern = /#\s*\[\s*tauri::command[^\]]*\]\s*(?:pub\s+)?(?:async\s+)?fn\s+([A-Za-z0-9_]+)/g;
  for (const match of text.matchAll(commandPattern)) commandNames.add(match[1]);
  const handlerPattern = /generate_handler!\s*\[([\s\S]*?)\]/g;
  for (const match of text.matchAll(handlerPattern)) {
    for (const raw of match[1].split(",")) {
      const name = raw.trim().split("::").at(-1)?.trim();
      if (name) handlerNames.add(name);
    }
  }
}

const actual = handlerNames.size > 0 ? handlerNames : commandNames;
const missing = [...expected].filter((name) => !actual.has(name));
const extra = [...actual].filter((name) => !expected.has(name));
if (missing.length || extra.length) {
  console.error(`COMMAND_SURFACE_FAIL: missing=[${missing}] extra=[${extra}] actual=[${[...actual].sort()}]`);
  process.exit(1);
}
console.log(`COMMAND_SURFACE_PASS: ${[...actual].sort().join(",")}`);
