import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync } from "node:fs";
import { readdir, readFile, writeFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

const root = new URL("../", import.meta.url);
const outputUrl = new URL("../THIRD_PARTY_LICENSES.md", import.meta.url);
const textsOutputUrl = new URL("../THIRD_PARTY_LICENSE_TEXTS.md", import.meta.url);
const targets = ["aarch64-apple-darwin", "x86_64-pc-windows-msvc"];
const rust = new Map();
const packageRoots = new Map();
const packageAuthors = new Map();
for (const target of targets) {
  const metadata = JSON.parse(
    execFileSync(
      "cargo",
      ["metadata", "--format-version", "1", "--offline", "--filter-platform", target],
      { cwd: root, encoding: "utf8", maxBuffer: 16 * 1024 * 1024 },
    ),
  );
  for (const item of metadata.packages) {
    packageRoots.set(`${item.name}@${item.version}`, dirname(item.manifest_path));
    packageAuthors.set(`${item.name}@${item.version}`, item.authors ?? []);
  }
}
const registryRoots = new Set(
  [...packageRoots.values()]
    .filter((path) => path.includes("/registry/src/"))
    .map((path) => dirname(path)),
);

function packageSourceRoot(id, name, version) {
  const exact = packageRoots.get(id);
  if (exact) return exact;
  for (const registryRoot of registryRoots) {
    const candidate = join(registryRoot, `${name}-${version}`);
    if (existsSync(candidate)) return candidate;
  }
  return null;
}

for (const target of targets) {
  const tree = execFileSync(
    "cargo",
    [
      "tree",
      "--workspace",
      "--target",
      target,
      "--edges",
      "normal",
      "--offline",
      "--prefix",
      "none",
      "--format",
      "{p}|{l}",
    ],
    { cwd: root, encoding: "utf8" },
  );
  for (const line of tree.split("\n")) {
    const [packagePart, license = ""] = line.split("|");
    const match = packagePart?.match(/^([^ ]+) v([^ ]+)/);
    if (!match || match[1].startsWith("codexhero-")) continue;
    if (!license.trim()) throw new Error(`Missing Rust license metadata: ${packagePart}`);
    const id = `${match[1]}@${match[2]}`;
    const current = rust.get(id) ?? {
      name: match[1],
      version: match[2],
      license: license.trim(),
      authors: packageAuthors.get(id) ?? [],
      platforms: new Set(),
      roots: new Set(),
    };
    current.platforms.add(target.includes("apple") ? "macOS" : "Windows");
    const packageRoot = packageSourceRoot(id, match[1], match[2]);
    if (!packageRoot) throw new Error(`Missing Rust package source path: ${id}`);
    current.roots.add(packageRoot);
    rust.set(id, current);
  }
}

const desktopPackageUrl = new URL("../apps/desktop/package.json", import.meta.url);
const desktopPackage = JSON.parse(await readFile(desktopPackageUrl, "utf8"));
const javascript = new Map();
const pending = Object.keys(desktopPackage.dependencies ?? {}).map((name) => ({
  name,
  require: createRequire(desktopPackageUrl),
}));
while (pending.length) {
  const next = pending.pop();
  const packageJsonPath = next.require.resolve(`${next.name}/package.json`);
  const packageJsonUrl = new URL(`file://${packageJsonPath}`);
  const item = JSON.parse(await readFile(packageJsonUrl, "utf8"));
  const id = `${item.name}@${item.version}`;
  if (javascript.has(id)) continue;
  const license = typeof item.license === "string" ? item.license : item.license?.type;
  if (!license) throw new Error(`Missing JavaScript license metadata: ${id}`);
  javascript.set(id, {
    name: item.name,
    version: item.version,
    license,
    homepage: item.homepage ?? item.repository?.url ?? "",
    roots: new Set([dirname(packageJsonPath)]),
  });
  const packageRequire = createRequire(packageJsonUrl);
  for (const dependency of Object.keys(item.dependencies ?? {})) {
    pending.push({ name: dependency, require: packageRequire });
  }
}

const rustRows = [...rust.values()].sort(
  (a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version),
);
const jsRows = [...javascript.values()].sort(
  (a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version),
);
const lines = [
  "# Third-party production dependencies",
  "",
  "> Generated from `Cargo.lock`/Cargo target resolution and `pnpm-lock.yaml`. Do not edit by hand.",
  "> This inventory records declared upstream license expressions; it is not legal advice and does not replace upstream license texts.",
  "",
  "## Rust — macOS and Windows production graph",
  "",
  "| Package | Version | Declared license | Authors | Platforms |",
  "| --- | --- | --- | --- | --- |",
  ...rustRows.map(
    (item) =>
      `| ${item.name} | ${item.version} | ${item.license} | ${item.authors.join("; ")} | ${[...item.platforms].sort().join(", ")} |`,
  ),
  "",
  "## JavaScript — production graph",
  "",
  "| Package | Version | Declared license | Homepage |",
  "| --- | --- | --- | --- |",
  ...jsRows.map(
    (item) =>
      `| ${item.name} | ${item.version} | ${item.license} | ${item.homepage ? `<${item.homepage}>` : ""} |`,
  ),
  "",
];
const output = lines.join("\n");
const licenseBlocks = new Map();
const missingLicenseTexts = [];
const licenseName = /^(?:licen[cs]e|copying|notice|unlicense|copyright)(?:[._-].*)?$/i;

async function collectLicenseTexts(kind, item) {
  let found = 0;
  for (const packageRoot of [...item.roots].sort()) {
    const entries = await readdir(packageRoot, { withFileTypes: true });
    for (const entry of entries.sort((a, b) => a.name.localeCompare(b.name))) {
      if (!entry.isFile() || !licenseName.test(entry.name)) continue;
      const content = (await readFile(`${packageRoot}/${entry.name}`, "utf8"))
        .replaceAll("\r\n", "\n")
        .split("\n")
        .map((line) => line.trimEnd())
        .join("\n")
        .trimEnd();
      if (!content) continue;
      found += 1;
      const hash = createHash("sha256").update(content).digest("hex");
      const block = licenseBlocks.get(hash) ?? {
        hash,
        content,
        names: new Set(),
        packages: new Set(),
        declaredLicenses: new Set(),
      };
      block.names.add(entry.name);
      block.packages.add(`${kind}: ${item.name}@${item.version}`);
      block.declaredLicenses.add(item.license);
      licenseBlocks.set(hash, block);
    }
  }
  if (found === 0) {
    missingLicenseTexts.push({ kind, item });
  }
}

for (const item of rustRows) await collectLicenseTexts("Rust", item);
for (const item of jsRows) await collectLicenseTexts("JavaScript", item);

const fallbackMappings = [];
const spdxPreference = ["MIT", "Apache-2.0", "BSD-3-Clause", "MPL-2.0", "Zlib"];
function expressionTokens(expression) {
  return spdxPreference.filter((token) =>
    expression.split(/\s+(?:OR|AND|WITH)\s+|\//).map((item) => item.trim()).includes(token),
  );
}
for (const missing of missingLicenseTexts) {
  const token = spdxPreference.find((candidate) => expressionTokens(missing.item.license).includes(candidate));
  const candidates = token
    ? [...licenseBlocks.values()].filter((block) =>
        [...block.declaredLicenses].some((expression) => expressionTokens(expression).includes(token)),
      )
    : [];
  candidates.sort((a, b) => {
    const aExact = [...a.declaredLicenses].includes(token) ? 0 : 1;
    const bExact = [...b.declaredLicenses].includes(token) ? 0 : 1;
    return aExact - bExact || a.content.length - b.content.length || a.hash.localeCompare(b.hash);
  });
  const block = candidates[0];
  if (!token || !block) {
    throw new Error(
      `No compatible SPDX license text for ${missing.kind} ${missing.item.name}@${missing.item.version} (${missing.item.license})`,
    );
  }
  block.packages.add(`${missing.kind}: ${missing.item.name}@${missing.item.version}`);
  fallbackMappings.push(
    `${missing.kind} ${missing.item.name}@${missing.item.version}: source archive omitted a root license file; authors ${missing.item.authors?.join("; ") || "not declared"}; mapped declared ${missing.item.license} to ${token} text ${block.hash}`,
  );
}

const sortedBlocks = [...licenseBlocks.values()].sort((a, b) =>
  [...a.names].sort().join(", ").localeCompare([...b.names].sort().join(", "))
  || a.hash.localeCompare(b.hash),
);
const textLines = [
  "# Third-party license texts",
  "",
  "> Generated from the exact production dependency source trees resolved by the lock files. Do not edit by hand.",
  "> Identical texts are deduplicated by SHA-256; package mappings preserve attribution.",
  "> When a registry source archive omits its repository-level license file, an allowed SPDX text from another resolved package is mapped explicitly below.",
  "",
];
if (fallbackMappings.length > 0) {
  textLines.push(
    "## Registry archives without a root license file",
    "",
    ...fallbackMappings.sort().map((item) => `- ${item}`),
    "",
  );
}
for (const [index, block] of sortedBlocks.entries()) {
  textLines.push(
    `## License block ${String(index + 1).padStart(3, "0")} — ${[...block.names].sort().join(", ")}`,
    "",
    `Packages: ${[...block.packages].sort().map((item) => `\`${item}\``).join(", ")}`,
    "",
    `SHA-256: \`${block.hash}\``,
    "",
    "~~~~text",
    block.content,
    "~~~~",
    "",
  );
}
const textsOutput = textLines.join("\n");

if (process.argv.includes("--check")) {
  const existing = await readFile(outputUrl, "utf8").catch(() => "");
  const existingTexts = await readFile(textsOutputUrl, "utf8").catch(() => "");
  if (existing !== output) {
    throw new Error("Third-party dependency inventory is stale; run pnpm licenses:generate.");
  }
  if (!existingTexts.startsWith("# Third-party license texts\n")) {
    throw new Error("Third-party license text bundle is missing or malformed.");
  }
  const missingMappings = [
    ...rustRows.map((item) => `Rust: ${item.name}@${item.version}`),
    ...jsRows.map((item) => `JavaScript: ${item.name}@${item.version}`),
  ].filter((mapping) => !existingTexts.includes(`\`${mapping}\``));
  if (missingMappings.length > 0) {
    throw new Error(
      `Third-party license text bundle is missing package mappings: ${missingMappings.join(", ")}`,
    );
  }
  console.log(
    `THIRD_PARTY_LICENSES_PASS: ${rustRows.length} Rust + ${jsRows.length} JavaScript packages; every package maps to a committed license text`,
  );
} else {
  await writeFile(outputUrl, output);
  await writeFile(textsOutputUrl, textsOutput);
  console.log(
    `THIRD_PARTY_LICENSES_WRITTEN: ${rustRows.length} Rust + ${jsRows.length} JavaScript packages, ${sortedBlocks.length} unique texts`,
  );
}
