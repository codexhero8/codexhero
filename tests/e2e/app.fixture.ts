import { expect, type Locator, type Page } from "@playwright/test";

export const CANARY_KEY =
  process.env.CODEXHERO_E2E_CANARY_KEY ?? "codexhero-local-non-secret-canary";

export const states = {
  loading: "loading",
  default: "default",
  connecting: "connecting",
  success: "success",
  connected: "connected",
  codexMissing: "codex-missing",
  codexVersionTooOld: "codex-version-too-old",
  error: "error",
  restoreConflict: "restore-conflict",
  restoreProgress: "restore-progress",
  restoreSuccess: "restore-success",
} as const;

export async function openState(
  page: Page,
  state: string,
  extra: Record<string, string> = {},
) {
  const params = new URLSearchParams({ e2eState: state, ...extra });
  await page.goto(`/?${params.toString()}`);
  await expect(page.locator("body")).toBeVisible();
}

export function primaryActions(page: Page): Locator {
  return page.locator(
    '[data-primary-action="true"], [data-testid="primary-action"], main button[data-variant="primary"]',
  );
}

export async function expectNoKeyMaterial(page: Page, key = CANARY_KEY) {
  const bodyText = await page.locator("body").innerText();
  expect(bodyText).not.toContain(key);
  expect(await page.content()).not.toContain(key);

  const values = await page.locator("input").evaluateAll((inputs) =>
    inputs.map((input) => (input as HTMLInputElement).value),
  );
  expect(values).not.toContain(key);
}
