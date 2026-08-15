#!/usr/bin/env node
import { createHash } from "node:crypto";
import { cp, mkdir, readdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";

const usage = `Usage:\n  node scripts/package-beta-release.mjs normalize --platform <macos-arm64|macos-x64|windows-x64> --version <vX.Y.Z-beta.N> --bundle-directory <directory> --output-directory <directory>\n  node scripts/package-beta-release.mjs checksums --version <vX.Y.Z-beta.N> --directory <directory>\n  node scripts/package-beta-release.mjs notes --version <vX.Y.Z-beta.N> --repository <owner/repository> --output <file>`;
const assetNames = {
  "macos-arm64": (version) => `codexhero-${version}-macos-arm64.dmg`,
  "macos-x64": (version) => `codexhero-${version}-macos-x64.dmg`,
  "windows-x64": (version) => `codexhero-${version}-windows-x64-setup.exe`,
};

function parseArgs() {
  const [command, ...raw] = process.argv.slice(2);
  const args = new Map();
  for (let index = 0; index < raw.length; index += 2) {
    const name = raw[index];
    const value = raw[index + 1];
    if (!name?.startsWith("--") || !value || args.has(name)) throw new Error(usage);
    args.set(name, value);
  }
  return { command, args };
}

function betaVersion(value) {
  if (!/^v\d+\.\d+\.\d+-beta\.\d+$/.test(value)) throw new Error(`Invalid beta tag: ${value}`);
  return value;
}

async function filesWithExtension(directory, extension) {
  const entries = await readdir(directory, { withFileTypes: true });
  const files = [];
  for (const entry of entries) {
    const candidate = path.join(directory, entry.name);
    if (entry.isDirectory()) files.push(...await filesWithExtension(candidate, extension));
    else if (entry.isFile() && entry.name.toLowerCase().endsWith(extension)) files.push(candidate);
  }
  return files.sort();
}

async function normalize(args) {
  const platform = args.get("--platform");
  const version = betaVersion(args.get("--version"));
  const input = args.get("--bundle-directory");
  const output = args.get("--output-directory");
  if (!platform || !input || !output || !assetNames[platform]) throw new Error(usage);
  const extension = platform.startsWith("macos-") ? ".dmg" : ".exe";
  const files = await filesWithExtension(input, extension);
  if (files.length !== 1) throw new Error(`Expected exactly one ${extension} installer in ${input}, found ${files.length}`);
  await rm(output, { recursive: true, force: true });
  await mkdir(output, { recursive: true });
  const destination = path.join(output, assetNames[platform](version));
  await cp(files[0], destination);
  console.log(`BETA_RELEASE_ASSET_PASS: ${destination}`);
}

async function checksums(args) {
  const version = betaVersion(args.get("--version"));
  const directory = args.get("--directory");
  if (!directory) throw new Error(usage);
  const expected = Object.values(assetNames).map((makeName) => makeName(version)).sort();
  const actual = (await readdir(directory, { withFileTypes: true }))
    .filter((entry) => entry.isFile() && entry.name !== "SHA256SUMS.txt")
    .map((entry) => entry.name)
    .sort();
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(`Release assets do not match expected files: ${actual.join(", ")}`);
  }
  const lines = await Promise.all(actual.map(async (name) => {
    const hash = createHash("sha256").update(await readFile(path.join(directory, name))).digest("hex");
    return `${hash}  ${name}`;
  }));
  await writeFile(path.join(directory, "SHA256SUMS.txt"), `${lines.join("\n")}\n`);
  console.log(`BETA_RELEASE_CHECKSUMS_PASS: ${actual.length} assets`);
}

async function notes(args) {
  const version = betaVersion(args.get("--version"));
  const repository = args.get("--repository");
  const output = args.get("--output");
  if (!repository || !/^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/.test(repository) || !output) {
    throw new Error(usage);
  }
  const [macosArm64, macosX64, windowsX64] = [
    assetNames["macos-arm64"](version),
    assetNames["macos-x64"](version),
    assetNames["windows-x64"](version),
  ];
  const body = `## 未签名 Beta

- macOS 12+：Apple Silicon 下载 \`${macosArm64}\`，Intel 下载 \`${macosX64}\`。
- Windows 10/11 x64：下载 \`${windowsX64}\`。
- 此版本未进行代码签名；请仅从本页面下载，并使用 \`SHA256SUMS.txt\` 校验文件。

Source: https://github.com/${repository}/tree/${version}
`;
  await writeFile(output, body);
  console.log(`BETA_RELEASE_NOTES_PASS: ${output}`);
}

try {
  const { command, args } = parseArgs();
  if (command === "normalize") await normalize(args);
  else if (command === "checksums") await checksums(args);
  else if (command === "notes") await notes(args);
  else throw new Error(usage);
} catch (error) {
  console.error(`BETA_RELEASE_ASSET_FAIL: ${error.message}`);
  process.exit(1);
}
