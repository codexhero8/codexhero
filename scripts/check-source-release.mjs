#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { lstat, readFile } from "node:fs/promises";
import path from "node:path";

const root = path.resolve(new URL("../", import.meta.url).pathname);
const output = execFileSync(
  "git",
  ["-c", "core.quotePath=false", "ls-files", "--cached", "--others", "--exclude-standard", "-z"],
  { cwd: root },
);
const files = output.toString("utf8").split("\0").filter(Boolean)
  .filter((file) => existsSync(path.join(root, file)))
  .sort();
const fileSet = new Set(files);
const failures = [];

const required = [
  ".gitattributes",
  ".gitignore",
  "Cargo.lock",
  "Cargo.toml",
  "LICENSE",
  "README.md",
  "SECURITY.md",
  "SOURCE_MANIFEST.md",
  "SOURCE_POLICY.md",
  "THIRD_PARTY_LICENSES.md",
  "THIRD_PARTY_LICENSE_TEXTS.md",
  "THIRD_PARTY_NOTICES.md",
  "pnpm-lock.yaml",
  "pnpm-workspace.yaml",
  "rust-toolchain.toml",
];
for (const file of required) if (!fileSet.has(file)) failures.push(`missing required source file: ${file}`);

if (fileSet.has(".gitattributes")) {
  const attributes = await readFile(path.join(root, ".gitattributes"), "utf8");
  const rules = attributes.split(/\r?\n/).map((line) => line.trim()).filter(Boolean);
  const pinnedCatalogRule = "crates/codexhero-core/resources/models.json text eol=lf";
  if (!rules.includes(pinnedCatalogRule)) {
    failures.push(`missing deterministic line-ending rule: ${pinnedCatalogRule}`);
  }
}

const forbiddenPrefixes = [
  "node_modules/",
  "target/",
  "test-results/",
  "playwright-report/",
  "release-evidence/",
  "release-assets/",
  "apps/desktop/dist/",
  "apps/desktop/node_modules/",
  "apps/desktop/src-tauri/binaries/codexhero-auth-helper-",
  "apps/desktop/src-tauri/gen/schemas/",
  "apps/desktop/src-tauri/icons/android/",
  "apps/desktop/src-tauri/icons/ios/",
  "docs/testing/LOCAL_TEST_REPORT_",
  "产品文档/assets/candidates/",
];
const forbiddenExtensions = new Set([
  ".a", ".app", ".cer", ".crt", ".der", ".dll", ".dmg", ".dylib", ".exe", ".gz", ".key",
  ".msi", ".o", ".p12", ".pem", ".pfx", ".rlib", ".rmeta", ".so", ".tar", ".zip",
]);
const allowedBinaryExtensions = new Set([".icns", ".ico", ".png"]);
const knownSyntheticKeys = [
  "sk-local-only",
  "sk-super-secret-canary",
];
const credentialPatterns = [
  /-----BEGIN (?:RSA |EC |OPENSSH |DSA )?PRIVATE KEY-----/,
  /\b(?:AKIA|ASIA)[0-9A-Z]{16}\b/,
  /\bgh[pousr]_[A-Za-z0-9]{30,}\b/,
  /\bgithub_pat_[A-Za-z0-9_]{50,}\b/,
  /\bAIza[0-9A-Za-z_-]{35}\b/,
  /\bxox[baprs]-[A-Za-z0-9-]{10,}\b/,
  /https?:\/\/[^\s/:@]+:[^\s/@]+@/,
];
const absoluteDeveloperPath = /(?:\/Users\/[^/\s]+\/|[A-Za-z]:\\Users\\[^\\\s]+\\)/;

function isCompiledExecutable(body) {
  if (body.length < 4) return false;
  const first4 = body.subarray(0, 4).toString("hex");
  return body.subarray(0, 4).equals(Buffer.from([0x7f, 0x45, 0x4c, 0x46]))
    || body.subarray(0, 2).equals(Buffer.from("MZ"))
    || ["feedface", "feedfacf", "cefaedfe", "cffaedfe", "cafebabe"].includes(first4);
}

for (const file of files) {
  if (forbiddenPrefixes.some((prefix) => file === prefix.slice(0, -1) || file.startsWith(prefix))) {
    failures.push(`forbidden generated/local path is stageable: ${file}`);
    continue;
  }
  const extension = path.extname(file).toLowerCase();
  if (forbiddenExtensions.has(extension) || file.endsWith(".dSYM")) {
    failures.push(`forbidden binary/archive/certificate is stageable: ${file}`);
    continue;
  }
  const absolute = path.join(root, file);
  let stat;
  try {
    stat = await lstat(absolute);
  } catch (error) {
    if (error?.code === "ENOENT") continue;
    throw error;
  }
  if (stat.isSymbolicLink()) {
    failures.push(`symlinks are not allowed in the source baseline: ${file}`);
    continue;
  }
  if (!stat.isFile()) continue;
  if (stat.size > 2 * 1024 * 1024) failures.push(`unexpected source file larger than 2 MiB: ${file}`);
  const body = await readFile(absolute);
  if (!allowedBinaryExtensions.has(extension) && isCompiledExecutable(body)) {
    failures.push(`compiled executable is stageable: ${file}`);
    continue;
  }
  if (allowedBinaryExtensions.has(extension) || body.includes(0)) continue;
  let text = body.toString("utf8");
  for (const synthetic of knownSyntheticKeys) text = text.replaceAll(synthetic, "[SYNTHETIC_TEST_KEY]");
  for (const pattern of credentialPatterns) {
    if (pattern.test(text)) failures.push(`credential-like content (${pattern}) in ${file}`);
  }
  if (absoluteDeveloperPath.test(text)) failures.push(`absolute developer path in ${file}`);
}

const workflowFiles = files.filter((file) => /^\.github\/workflows\/.*\.ya?ml$/.test(file));
for (const file of workflowFiles) {
  const text = await readFile(path.join(root, file), "utf8");
  for (const match of text.matchAll(/^\s*-?\s*uses:\s*[^@\s]+@([^\s#]+)/gm)) {
    if (!/^[0-9a-f]{40}$/.test(match[1])) failures.push(`mutable GitHub Action ref in ${file}: @${match[1]}`);
  }
}

const v3ReferenceName = /^codexhero-v3-(?:01|02|03|04|04b|06|07|08|10)-.+\.png$/;
const productImages = files.filter(
  (file) => file.startsWith("\u4ea7\u54c1\u6587\u6863/assets/") && v3ReferenceName.test(path.basename(file)),
);
const testImages = files.filter(
  (file) => file.startsWith("tests/visual/reference/") && v3ReferenceName.test(path.basename(file)),
);
if (productImages.length !== 12) failures.push(`expected 12 approved or historical product reference images, found ${productImages.length}`);
if (testImages.length !== 12) failures.push(`expected 12 visual test reference images, found ${testImages.length}`);
for (const productImage of productImages) {
  const testImage = `tests/visual/reference/${path.basename(productImage)}`;
  if (!fileSet.has(testImage)) {
    failures.push(`missing matching test reference: ${testImage}`);
    continue;
  }
  const [productBody, testBody] = await Promise.all([
    readFile(path.join(root, productImage)),
    readFile(path.join(root, testImage)),
  ]);
  const hash = (body) => createHash("sha256").update(body).digest("hex");
  if (hash(productBody) !== hash(testBody)) failures.push(`reference image copies differ: ${productImage}`);
}

if (failures.length) {
  console.error(`SOURCE_RELEASE_FAIL (${failures.length}):\n${failures.join("\n")}`);
  process.exit(1);
}
const bytes = await Promise.all(files.map(async (file) => (await lstat(path.join(root, file))).size));
console.log(`SOURCE_RELEASE_PASS: ${files.length} files, ${bytes.reduce((sum, size) => sum + size, 0)} bytes, 12/12 paired v3 references`);
