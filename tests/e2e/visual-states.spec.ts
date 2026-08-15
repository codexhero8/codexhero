import { expect, test } from "@playwright/test";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { openState, states } from "./app.fixture";

const approvedV3States = [
  ["01-model-key", states.default, {}, /选择模型，输入 Key，直接使用 Codex/, 1566, 1005],
  ["02-connect-progress", states.connecting, {}, /正在安全接入 DeepSeek-V4-Flash/, 1536, 1024],
  ["03-connect-success", states.success, {}, /DeepSeek-V4-Flash 已接入/, 1536, 1024],
  ["04-connected-model-management", states.connected, {}, /DeepSeek 已接入/, 1565, 1005],
  ["04b-pending-pro", states.connected, { selectedModel: "pro" }, /DeepSeek 已接入/, 1565, 1005],
  ["06-restore-confirm", states.restoreConflict, {}, /检测到接入后的配置变化/, 1566, 1004],
  ["07-restore-progress", states.restoreProgress, {}, /正在恢复接入前配置/, 1566, 1004],
  ["08-restore-success", states.restoreSuccess, {}, /已恢复接入前配置/, 1566, 1004],
] as const;

test.beforeAll(async () => {
  await mkdir(path.resolve("test-results/visual/current"), { recursive: true });
});

test("13-startup-check captures the read-only device scan", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await openState(page, states.loading);
  await expect(page.getByRole("heading", { name: "正在检查这台设备" })).toBeVisible();
  await page.screenshot({
    path: path.resolve("test-results/visual/current/13-startup-check.png"),
    animations: "disabled",
    fullPage: false,
  });
});

for (const [name, state, extra, heading, width, height] of approvedV3States) {
  test(`${name} captures the approved product state at reference dimensions`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await openState(page, state, extra);
    await expect(page.getByRole("heading", { name: heading })).toBeVisible();
    await expect(page.getByTestId("nav-deepseek")).toBeVisible();
    await expect(page.getByTestId("nav-connection")).toBeVisible();
    await expect(page.getByTestId("nav-settings")).toBeVisible();
    await page.evaluate(async () => {
      await document.fonts.ready;
      await new Promise<void>((resolve) => requestAnimationFrame(() => requestAnimationFrame(() => resolve())));
    });
    // Force the fixed sidebar compositor layer to paint before the full-page evidence capture.
    await page.locator(".app-sidebar").screenshot({ animations: "disabled" });
    await page.screenshot({
      path: path.resolve(`test-results/visual/current/${name}.png`),
      animations: "disabled",
      fullPage: false,
    });
  });
}

test("10-connection-status captures the approved connection evidence page", async ({ page }) => {
  await page.setViewportSize({ width: 1566, height: 1004 });
  await openState(page, states.connected);
  await page.getByRole("button", { name: "连接状态" }).click();
  await expect(page.getByRole("heading", { name: "连接状态" })).toBeVisible();
  await page.screenshot({
    path: path.resolve("test-results/visual/current/10-connection-status.png"),
    animations: "disabled",
    fullPage: false,
  });
});

for (const [name, state, heading] of [
  ["supplemental-error", states.error, /API Key 验证失败/],
  ["supplemental-codex-prerequisite", states.codexMissing, /先准备好 Codex/],
] as const) {
  test(`${name} remains visually reachable`, async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 820 });
    await openState(page, state);
    await expect(page.getByRole("heading", { name: heading })).toBeVisible();
    await page.screenshot({
      path: path.resolve(`test-results/visual/current/${name}.png`),
      animations: "disabled",
      fullPage: false,
    });
  });
}

test("supplemental-settings remains visually reachable", async ({ page }) => {
  await page.setViewportSize({ width: 1566, height: 1005 });
  await openState(page, states.connected);
  await page.getByRole("button", { name: "设置" }).click();
  await expect(page.getByRole("heading", { name: "设置" })).toBeVisible();
  await page.screenshot({
    path: path.resolve("test-results/visual/current/supplemental-settings.png"),
    animations: "disabled",
    fullPage: false,
  });
});

test("connected state remains usable at the minimum supported window", async ({ page }) => {
  await page.setViewportSize({ width: 1080, height: 720 });
  await openState(page, states.connected);
  await expect(page.getByRole("button", { name: "打开 Codex" })).toBeInViewport();
  await expect(page.getByRole("button", { name: /恢复接入前配置/ })).toBeInViewport();
});

test("default setup flow is balanced and complete at the native window size", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await openState(page, states.default);

  await expect(page.getByRole("heading", { name: "选择模型，输入 Key，直接使用 Codex" })).toBeInViewport();
  await expect(page.getByRole("button", { name: /安全接入 Flash 并打开 Codex/ })).toBeInViewport();
  await expect(page.getByText("准备就绪", { exact: true })).toBeInViewport();
  await expect(page.getByText("使用 DeepSeek 官方 Codex 接入方式", { exact: true })).toBeInViewport();
  await page.screenshot({
    path: path.resolve("test-results/visual/current/supplemental-default-native-balanced.png"),
    animations: "disabled",
    fullPage: false,
  });
});

test("200 percent zoom keeps the primary action reachable", async ({ page }) => {
  await openState(page, states.default);
  await page.evaluate(() => {
    document.documentElement.style.zoom = "2";
  });
  const action = page.getByRole("button", { name: /安全接入 Flash 并打开 Codex/ });
  await action.scrollIntoViewIfNeeded();
  await expect(action).toBeVisible();
});

test("200 percent zoom keeps the protected restore confirmation reachable", async ({ page }) => {
  await openState(page, states.restoreConflict);
  await page.evaluate(() => {
    document.documentElement.style.zoom = "2";
  });
  const action = page.getByRole("button", { name: "确认并恢复接入前配置" });
  await action.scrollIntoViewIfNeeded();
  await expect(action).toBeVisible();
});

test("restore progress remains legible with reduced motion", async ({ page }) => {
  await page.emulateMedia({ reducedMotion: "reduce" });
  await openState(page, states.restoreProgress);
  await expect(page.getByRole("heading", { name: "正在恢复接入前配置" })).toBeVisible();
  await expect(page.getByRole("list", { name: "恢复进度" })).toContainText("保护当前配置");
  await expect(page.getByRole("list", { name: "恢复进度" })).toContainText("移除 DeepSeek API Key");
});

test("12-open-codex-feedback captures the visible novice next step", async ({ page }) => {
  await page.setViewportSize({ width: 1280, height: 820 });
  await openState(page, states.connected);
  await page.getByRole("button", { name: "打开 Codex" }).click();
  await expect(page.getByTestId("codex-launch-notice")).toContainText("发送任意新消息即可确认 DeepSeek 连接");
  await page.screenshot({
    path: path.resolve("test-results/visual/current/supplemental-open-codex-feedback.png"),
    animations: "disabled",
    fullPage: false,
  });
});
