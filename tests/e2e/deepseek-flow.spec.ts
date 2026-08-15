import { expect, test } from "@playwright/test";
import {
  CANARY_KEY,
  expectNoKeyMaterial,
  openState,
  primaryActions,
  states,
} from "./app.fixture";

test("empty API key cannot start connection", async ({ page }) => {
  await openState(page, states.default);
  const input = page.getByLabel(/API Key/i);
  await expect(input).toHaveValue("");
  await expect(page.getByRole("button", { name: /安全接入 Flash 并打开 Codex/ })).toBeDisabled();
});

test("startup check explains that it is read-only while the environment is loading", async ({ page }) => {
  await openState(page, states.loading);
  await expect(page.getByRole("heading", { name: "正在检查这台设备" })).toBeVisible();
  await expect(page.getByText("只读取本机状态，不修改配置，也不会保存 API Key。")).toBeVisible();
  await expect(primaryActions(page)).toHaveCount(0);
  await expect(page.getByTestId("api-key-input")).toHaveCount(0);
});

test("missing Codex is stopped before Key entry and provides one executable recovery path", async ({ page }) => {
  await openState(page, states.codexMissing);
  await expect(page.getByRole("heading", { name: "先准备好 Codex" })).toBeVisible();
  await expect(page.getByText(/Codex CLI.*带 Codex 的 ChatGPT 官方桌面客户端/)).toBeVisible();
  await expect(page.getByTestId("api-key-input")).toHaveCount(0);
  await expect(primaryActions(page)).toHaveCount(1);
  await expect(page.getByRole("button", { name: "重新检测 Codex" })).toBeVisible();
  await expect(page.getByRole("link", { name: /下载 ChatGPT 官方桌面客户端/ })).toHaveAttribute("href", "https://chatgpt.com/zh-Hans-CN/codex/");
});

test("outdated Codex client is distinguished from a missing installation", async ({ page }) => {
  await openState(page, states.codexVersionTooOld);
  await expect(page.getByRole("heading", { name: "更新 Codex 后继续" })).toBeVisible();
  await expect(page.getByText(/低于 0\.144\.0/)).toBeVisible();
  await expect(page.getByTestId("api-key-input")).toHaveCount(0);
  await expect(primaryActions(page)).toHaveCount(1);
  await expect(page.getByRole("button", { name: "重新检测 Codex" })).toBeVisible();
});

test("API key visibility is temporary and returns to hidden after submission", async ({ page }) => {
  await openState(page, states.default);
  const input = page.getByLabel(/API Key/i);
  await input.fill(CANARY_KEY);
  await expect(input).toHaveAttribute("type", "password");
  await page.getByRole("button", { name: "临时显示密钥" }).click();
  await expect(input).toHaveAttribute("type", "text");
  await page.getByRole("button", { name: "隐藏密钥" }).click();
  await expect(input).toHaveAttribute("type", "password");
  await page.getByRole("button", { name: /安全接入 Flash 并打开 Codex/ }).click();
  await expectNoKeyMaterial(page);
});

test("fixed sidebar exposes only the three approved pages and preserves DeepSeek state", async ({ page }) => {
  await openState(page, states.connected);
  const navigation = page.getByRole("navigation", { name: "主要导航" });
  await expect(navigation.getByRole("button")).toHaveCount(3);
  await expect(navigation.getByRole("button")).toHaveText(["DeepSeek", "连接状态", "设置"]);

  await navigation.getByRole("button", { name: "连接状态" }).click();
  await expect(page.getByRole("heading", { name: "连接状态" })).toBeFocused();
  await expect(page.getByText("刚刚已重新验证。")).toBeVisible();
  await expect(page.getByText("在 Codex 中发送一条新消息")).toBeVisible();

  await navigation.getByRole("button", { name: "设置" }).click();
  await expect(page.getByRole("heading", { name: "设置" })).toBeFocused();
  await expect(page.getByText("macOS · Windows")).toBeVisible();

  await navigation.getByRole("button", { name: "DeepSeek" }).click();
  await expect(page.getByRole("heading", { name: "DeepSeek 已接入" })).toBeFocused();
  await expect(page.getByTestId("api-key-input")).toHaveCount(0);
});

test("settings re-detects Codex without adding a new public command", async ({ page }) => {
  await openState(page, states.default);
  await page.getByRole("button", { name: "设置" }).click();
  await page.getByTestId("redetect-codex").click();
  await expect(page.getByRole("status")).toContainText("检测完成：Codex 0.144.0 可用。");
  await expect(page.getByText("~/.codex")).toBeVisible();
});

test("connection status primary action opens Codex without overstating request verification", async ({ page }) => {
  await openState(page, states.connected);
  await page.getByRole("button", { name: "连接状态" }).click();
  await expect(page.getByText("刚刚已重新验证。")).toBeVisible();
  await page.getByRole("button", { name: /打开 Codex 发送测试消息/ }).click();
  await expect(page.getByTestId("codex-launch-notice")).toContainText("Codex 已打开。发送任意新消息即可确认 DeepSeek 连接。");
  await expect(page.getByRole("heading", { name: "连接状态" })).toBeVisible();
});

test("connection status automatically refreshes and also supports one-click revalidation", async ({ page }) => {
  await openState(page, states.connected);
  await page.getByRole("button", { name: "连接状态" }).click();
  await expect(page.getByText("刚刚已重新验证。")).toBeVisible();
  await page.getByRole("button", { name: "刷新本机状态" }).click();
  await expect(page.getByText("刚刚已重新验证。")).toBeVisible();
});

test("success and connected actions remain operable without revealing a Key", async ({ page }) => {
  await openState(page, states.success);
  await page.getByRole("button", { name: "打开 Codex" }).click();
  await expect(page.getByTestId("codex-launch-notice")).toContainText("Codex 已打开。发送任意新消息即可确认 DeepSeek 连接。");
  await expect(page.getByRole("heading", { name: "DeepSeek-V4-Flash 已接入" })).toBeVisible();

  await openState(page, states.connected);
  await page.getByRole("button", { name: "打开 Codex" }).click();
  await expect(page.getByTestId("codex-launch-notice")).toContainText("Codex 已打开。发送任意新消息即可确认 DeepSeek 连接。");
  await page.getByRole("button", { name: "替换 API Key" }).click();
  await expect(page.getByTestId("api-key-input")).toHaveValue("");
  await expect(page.getByRole("button", { name: "验证并更换 Key" })).toBeDisabled();
  await expectNoKeyMaterial(page);
});

test("submitted API key is cleared instead of retained or echoed", async ({ page }) => {
  await openState(page, states.default);
  const input = page.getByLabel(/API Key/i);
  await input.fill(CANARY_KEY);
  await page.getByRole("button", { name: /安全接入 Flash 并打开 Codex/ }).click();
  await expectNoKeyMaterial(page);
});

test("first connection defaults to Flash and can explicitly connect Pro", async ({ page }) => {
  await openState(page, states.default);
  await expect(page.getByRole("radio", { name: /DeepSeek-V4-Flash/ })).toBeChecked();
  await page.locator("label", { hasText: "DeepSeek-V4-Pro" }).click();
  await expect(page.getByRole("button", { name: /安全接入 Pro 并打开 Codex/ })).toBeDisabled();
  await page.getByLabel(/API Key/i).fill(CANARY_KEY);
  await page.getByRole("button", { name: /安全接入 Pro 并打开 Codex/ }).click();
  await expect(page.getByText(/deepseek-v4-pro/i)).toBeVisible();
  await expectNoKeyMaterial(page);
});

test("connected users switch to Pro without re-entering a Key and failures keep Flash", async ({ page }) => {
  await openState(page, states.connected);
  await expect(page.getByText("DeepSeek-V4-Flash", { exact: true }).first()).toBeVisible();
  await page.locator("label", { hasText: "DeepSeek-V4-Pro" }).click();
  await expect(page.getByText("待切换")).toBeVisible();
  await page.getByTestId("switch-model-button").click();
  await expect(page.getByRole("heading", { name: "DeepSeek-V4-Pro 已切换" })).toBeVisible();
  await expectNoKeyMaterial(page);

  await openState(page, states.connected, { switchFailure: "1" });
  await page.locator("label", { hasText: "DeepSeek-V4-Pro" }).click();
  await page.getByTestId("switch-model-button").click();
  await expect(page.getByRole("heading", { name: "模型切换未完成" })).toBeVisible();
  await expect(page.getByText("当前模型和 API Key 保持不变")).toBeVisible();
  await page.getByRole("button", { name: "继续使用当前模型" }).click();
  await expect(page.getByRole("heading", { name: "DeepSeek 已接入" })).toBeVisible();
  await expect(page.getByText("DeepSeek-V4-Flash", { exact: true }).first()).toBeVisible();
  await expectNoKeyMaterial(page);
});

test("replacing the Key retains the verified Pro model", async ({ page }) => {
  await openState(page, states.connected, { currentModel: "pro" });
  await expect(page.getByText("DeepSeek-V4-Pro", { exact: true }).first()).toBeVisible();
  await page.getByTestId("replace-key-button").click();
  await page.getByLabel(/API Key/i).fill(CANARY_KEY);
  await page.getByTestId("connect-button").click();
  await expect(page.getByRole("heading", { name: "API Key 已安全更换" })).toBeVisible();
  await expect(page.getByText(/deepseek-v4-pro/i)).toBeVisible();
  await expectNoKeyMaterial(page);
});

test("connection progress exposes the five ordered stages through one polite live region", async ({ page }) => {
  await openState(page, states.connecting);
  const live = page.locator('[aria-live="polite"]');
  await expect(live).toHaveCount(1);

  const stageNames = [
    "检查 Codex 环境",
    "保护现有配置",
    "验证 DeepSeek API Key",
    "写入并复核 Flash 配置",
    "打开 Codex",
  ];
  for (const name of stageNames) await expect(page.getByText(name, { exact: false })).toBeVisible();
});

test("invalid API key failure reports no configuration change and one recovery action", async ({ page }) => {
  await openState(page, states.error, { error: "invalid_key" });
  await expect(page.getByText(/API Key.*(无效|不可用|验证失败)|密钥无效/i)).toBeVisible();
  await expect(page.getByText(/配置.*(未|没有).*修改/)).toBeVisible();
  await expect(page.getByText("配置安全")).toBeVisible();
  await expect(primaryActions(page)).toHaveCount(1);
  await expectNoKeyMaterial(page);
});

const actionableFailures = [
  ["quota", /额度|余额/, /充值|检查.*额度/],
  ["network", /网络|连接/, /检查网络|重试/],
  ["rate_limited", /频繁|限流/, /稍后重试/],
  ["service", /服务.*不可用|暂时无法/, /稍后重试/],
  ["version_too_old", /版本.*过低|0\.144\.0/, /升级 Codex/],
  ["codex_missing", /未.*安装|找不到 Codex/, /安装 Codex/],
  ["config_syntax", /配置.*语法|config\.toml/, /修复.*配置/],
  ["permission", /权限|无法.*访问/, /检查.*权限/],
  ["external_conflict", /配置.*变更|冲突/, /确认并恢复接入前配置/],
  ["snapshot_corrupt", /快照.*损坏/, /导出.*诊断|停止/],
  ["rollback_failed", /无法.*回滚|恢复.*失败/, /导出.*诊断|停止/],
  ["codex_launch_failed", /无法.*启动 Codex|Codex.*启动失败/, /确认 Codex|重新打开/],
] as const;

for (const [error, message, action] of actionableFailures) {
  test(`${error} is classified with a redacted message and one corrective action`, async ({ page }) => {
    await openState(page, states.error, { error });
    await expect(page.locator("main")).toContainText(message);
    await expect(page.locator("main")).toContainText(action);
    await expect(primaryActions(page)).toHaveCount(1);
    await expectNoKeyMaterial(page);
  });
}

test("Codex prerequisite errors link to the official executable fix instead of looping home", async ({ page }) => {
  for (const error of ["codex_missing", "version_too_old"]) {
    await openState(page, states.error, { error });
    const action = page.getByTestId("primary-action");
    await expect(action).toHaveAttribute("href", "https://chatgpt.com/zh-Hans-CN/codex/");
    await expect(primaryActions(page)).toHaveCount(1);
  }
});

test("NeedsAttention blocks automatic retry and exposes only the safe action", async ({ page }) => {
  await openState(page, "needs-attention");
  await expect(page.getByRole("heading", { name: /需要.*确认|NeedsAttention/i })).toBeVisible();
  await expect(page.getByText(/自动写入已停止|不会.*(自动|继续).*写/)).toBeVisible();
  await expect(primaryActions(page)).toHaveCount(1);
});

test("returning connected state never reveals a saved key", async ({ page }) => {
  await openState(page, states.connected);
  await expect(page.getByText("DeepSeek 已接入", { exact: false })).toBeVisible();
  await expect(page.getByRole("button", { name: "打开 Codex" })).toBeVisible();
  await expect(page.getByRole("button", { name: /替换 API Key/ })).toBeVisible();
  await expectNoKeyMaterial(page);
});

test("home keeps one primary action and hides configuration jargon", async ({ page }) => {
  await openState(page, states.default);
  await expect(primaryActions(page)).toHaveCount(1);
  await expect(page.locator("main")).not.toContainText(/Base URL|Responses|provider|model_provider/i);
});

test("every product state keeps at most one active primary action", async ({ page }) => {
  const productStates = [
    states.default,
    states.loading,
    states.codexMissing,
    states.codexVersionTooOld,
    states.connecting,
    states.success,
    states.connected,
    states.error,
    states.restoreConflict,
    states.restoreSuccess,
  ];

  for (const state of productStates) {
    await openState(page, state);
    const activePrimaryCount = await page.locator('[data-primary-action="true"]').evaluateAll((elements) =>
      elements.filter((element) => !element.closest("[inert]") && getComputedStyle(element).visibility !== "hidden").length,
    );
    expect(activePrimaryCount, `${state} should not force a novice to choose between multiple primary actions`).toBeLessThanOrEqual(1);
  }
});

test("safe restore completes from the connected page with one click", async ({ page }) => {
  await openState(page, states.connected);
  const trigger = page.getByRole("button", { name: /恢复接入前配置/ });
  await trigger.click();
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(page.getByRole("heading", { name: "已恢复接入前配置" })).toBeVisible();
  await page.getByRole("button", { name: "打开 Codex 使用接入前配置" }).click();
  await page.getByRole("button", { name: "重新接入 DeepSeek" }).click();
  await expect(page.getByTestId("api-key-input")).toHaveValue("");
});

test("failure technical details can be expanded without exposing Key material", async ({ page }) => {
  await openState(page, states.error);
  const details = page.getByTestId("technical-details");
  await details.getByText("技术详情").click();
  await expect(details).toHaveAttribute("open", "");
  await expect(details).toContainText("敏感内容已隐藏");
  await expectNoKeyMaterial(page);
});

test("managed external changes require one nontechnical confirmation", async ({ page }) => {
  await openState(page, states.restoreConflict);
  await expect(page.getByRole("heading", { name: "检测到接入后的配置变化" })).toBeVisible();
  await expect(page.getByTestId("restore-change-summary")).toContainText("模型选择");
  await expect(page.getByTestId("restore-change-summary")).toContainText("认证方式");
  await expect(page.getByRole("radio")).toHaveCount(0);
  await expect(primaryActions(page)).toBeEnabled();
  await expect(page.locator("body")).not.toContainText(/model_provider|auth\.command|config\.toml/);
});

test("one confirmation restores all managed settings and cancel remains safe", async ({ page }) => {
  await openState(page, states.restoreConflict);
  await page.getByRole("button", { name: "暂不恢复" }).click();
  await expect(page.getByRole("heading", { name: "DeepSeek 已接入" })).toBeVisible();

  await openState(page, states.restoreConflict);
  await primaryActions(page).click();
  await expect(page.getByRole("heading", { name: "已恢复接入前配置" })).toBeVisible();
  await expect(page.getByText("DeepSeek API Key 已从本机安全存储删除")).toBeVisible();
});

test("removed product areas are absent from UI and navigation", async ({ page }) => {
  await openState(page, states.default);
  const forbidden = /插件|Skill 市场|模型市场|诊断中心|修复中心|Dashboard|ProviderSetup|OtherIssues/i;
  await expect(page.locator("body")).not.toContainText(forbidden);
  const links = await page.locator("a").allInnerTexts();
  expect(links.join("\n")).not.toMatch(forbidden);
});

test("the simple three-item navigation remains visible on result and failure pages", async ({ page }) => {
  for (const state of [states.success, states.connected, states.error, states.restoreSuccess]) {
    await openState(page, state);
    const navigation = page.getByRole("navigation", { name: "主要导航" });
    await expect(navigation).toBeVisible();
    await expect(navigation.getByRole("button")).toHaveText(["DeepSeek", "连接状态", "设置"]);
  }
});
