#!/usr/bin/env node
import { readFile, readdir } from "node:fs/promises";
import path from "node:path";

const roots = ["apps/desktop/src", "apps/desktop/src-tauri/src", "src", "src-tauri/src", "crates"].map((item) => path.resolve(item));
const allowedExtensions = new Set([".ts", ".tsx", ".js", ".jsx", ".rs", ".html", ".css", ".toml"]);
const forbidden = [
  /PluginKeepalive/i,
  /CapabilityProbe/i,
  /ProviderSetup/i,
  /OtherIssues/i,
  /RepairCenter/i,
  /Diagnostics(?:Screen|Page|Route|Center)/i,
  /model\s*(market|marketplace|provider\s*picker|generic\s*selector)/i,
  /skill\s*market/i,
  /CDP\s*(inject|injection)/i,
  /cn-bridge/i,
];

const hits = [];
async function walk(dir) {
  for (const entry of await readdir(dir, { withFileTypes: true }).catch(() => [])) {
    const file = path.join(dir, entry.name);
    if (entry.isDirectory()) await walk(file);
    else if (entry.isFile() && allowedExtensions.has(path.extname(file))) {
      const text = await readFile(file, "utf8");
      for (const pattern of forbidden) if (pattern.test(text)) hits.push(`${path.relative(process.cwd(), file)}:${pattern}`);
    }
  }
}
await Promise.all(roots.map(walk));
if (hits.length) {
  console.error(`PRODUCT_SCOPE_FAIL:\n${hits.join("\n")}`);
  process.exit(1);
}
console.log("PRODUCT_SCOPE_PASS: no legacy provider-market or plugin product surface detected");
