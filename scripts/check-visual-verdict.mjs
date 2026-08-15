import { createHash } from "node:crypto";
import { readFile } from "node:fs/promises";

const sourceLockOnly = process.argv.includes("--source-lock-only");

const verdictPath = new URL("../docs/testing/visual-ralph-verdict.json", import.meta.url);
const verdict = JSON.parse(await readFile(verdictPath, "utf8"));
const expectedStates = [
  "01-model-key",
  "02-connect-progress",
  "03-connect-success",
  "04-connected-model-management",
  "04b-pending-pro",
  "06-restore-confirm",
  "07-restore-progress",
  "08-restore-success",
  "10-connection-status",
  "supplemental-error",
  "supplemental-codex-prerequisite",
  "supplemental-settings",
  "supplemental-open-codex-feedback",
  "13-startup-check",
];

if (
  verdict.method !== "contract_adapted_perceptual_review"
  || verdict.classification !== "contract-adapted-high-fidelity"
  || verdict.pixel1To1 !== false
  || verdict.threshold !== 90
) {
  throw new Error("Contract-adapted visual verdict metadata is invalid.");
}

const scoreByState = new Map(verdict.results.map((item) => [item.state, item.score]));
for (const state of expectedStates) {
  const score = scoreByState.get(state);
  if (typeof score !== "number" || score < verdict.threshold) {
    throw new Error(`${state} is missing a passing contract-adapted visual review score.`);
  }
}
if (scoreByState.size !== expectedStates.length) {
  throw new Error("Visual review verdict contains an unexpected state set.");
}

const aggregate = Number(
  (expectedStates.reduce((sum, state) => sum + scoreByState.get(state), 0) / expectedStates.length).toFixed(1),
);
if (aggregate !== verdict.aggregate || aggregate < verdict.threshold) {
  throw new Error(`Contract-adapted visual aggregate mismatch: expected ${verdict.aggregate}, got ${aggregate}.`);
}

for (const [relativePath, expectedHash] of Object.entries(verdict.reviewedFileSha256)) {
  const contents = await readFile(new URL(`../${relativePath}`, import.meta.url));
  const actualHash = createHash("sha256").update(contents).digest("hex");
  if (actualHash !== expectedHash) {
    throw new Error(`${relativePath} changed after the contract-adapted visual review; rerun the review.`);
  }
}

if (!sourceLockOnly) {
  for (const [relativePath, expectedHash] of Object.entries(verdict.reviewedScreenshotSha256 ?? {})) {
    const contents = await readFile(new URL(`../${relativePath}`, import.meta.url));
    const actualHash = createHash("sha256").update(contents).digest("hex");
    const alternates = verdict.reviewedScreenshotSha256Alternates?.[relativePath] ?? [];
    if (actualHash !== expectedHash && !alternates.includes(actualHash)) {
      throw new Error(`${relativePath} differs from the reviewed visual evidence.`);
    }
  }
}

const screenshotEvidence = sourceLockOnly
  ? "reviewed source lock verified; platform-rasterized screenshot hashes intentionally not compared"
  : "reviewed screenshot hashes verified";
console.log(
  `Contract-adapted visual PASS: ${expectedStates.length}/${expectedStates.length} states, aggregate ${aggregate}; ${screenshotEvidence}; direct manual review, no Ralph workflow; pixel 1:1 is not claimed.`,
);
