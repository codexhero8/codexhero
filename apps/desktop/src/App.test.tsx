import { act, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { CodexHeroApp } from "./App";
import { createMockDeepSeekService } from "./api/mock";
import type { DeepSeekService, RestorePreview } from "./api/types";

const windowMocks = vi.hoisted(() => ({
  close: vi.fn<() => Promise<void>>(),
  minimize: vi.fn<() => Promise<void>>(),
  toggleMaximize: vi.fn<() => Promise<void>>(),
  emit: vi.fn<() => Promise<void>>(),
}));

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => windowMocks,
}));

vi.mock("@tauri-apps/api/event", () => ({
  emit: windowMocks.emit,
}));

describe("codexhero DeepSeek single-task UI", () => {
  it("provides exactly three sidebar destinations and moves focus to the selected page", async () => {
    const user = userEvent.setup();
    render(<CodexHeroApp service={createMockDeepSeekService("connected")} />);

    expect(await screen.findByRole("navigation", { name: "主要导航" })).toBeInTheDocument();
    const links = screen.getByRole("navigation", { name: "主要导航" }).querySelectorAll("button");
    expect(links).toHaveLength(3);
    expect(Array.from(links).map((button) => button.textContent)).toEqual(["DeepSeek", "连接状态", "设置"]);

    await user.click(screen.getByRole("button", { name: "连接状态" }));
    expect(screen.getByRole("heading", { name: "连接状态" })).toHaveFocus();
    expect(await screen.findByText("刚刚已重新验证。")).toBeInTheDocument();
    expect(screen.getByText(/发送一条新消息即可确认/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "设置" }));
    expect(screen.getByRole("heading", { name: "设置" })).toHaveFocus();
    expect(screen.getByText("macOS · Windows")).toBeInTheDocument();
  });

  it("re-detects Codex through the existing state command and updates read-only settings", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("default");
    let reads = 0;
    const service: DeepSeekService = {
      ...base,
      async getDeepSeekState() {
        reads += 1;
        const state = await base.getDeepSeekState();
        return reads > 1 ? { ...state, codexVersion: "0.145.0" } : state;
      },
    };
    render(<CodexHeroApp service={service} />);
    await screen.findByTestId("api-key-input");
    await user.click(screen.getByRole("button", { name: "设置" }));
    await user.click(screen.getByTestId("redetect-codex"));

    expect(await screen.findByText("检测完成：Codex 0.145.0 可用。")).toBeInTheDocument();
    expect(reads).toBe(2);
  });

  it("blocks API Key entry until a usable Codex installation is detected", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("default");
    let reads = 0;
    const service: DeepSeekService = {
      ...base,
      async getDeepSeekState() {
        reads += 1;
        const state = await base.getDeepSeekState();
        return reads === 1
          ? {
              ...state,
              codexInstalled: false,
              codexVersion: undefined,
              codexDetectionStatus: "not_found",
              baselineAvailable: false,
            }
          : state;
      },
    };

    render(<CodexHeroApp service={service} />);

    expect(await screen.findByRole("heading", { name: "先准备好 Codex" })).toBeInTheDocument();
    expect(screen.getByText(/Codex CLI.*带 Codex 的 ChatGPT 官方桌面客户端/)).toBeInTheDocument();
    expect(screen.queryByTestId("api-key-input")).not.toBeInTheDocument();
    expect(screen.getByRole("link", { name: /下载 ChatGPT 官方桌面客户端/ })).toHaveAttribute("href", "https://chatgpt.com/zh-Hans-CN/codex/");

    await user.click(screen.getByTestId("redetect-codex-home"));

    expect(await screen.findByTestId("api-key-input")).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "选择模型，输入 Key，直接使用 Codex" })).toBeInTheDocument();
    expect(reads).toBe(2);
  });

  it("distinguishes an outdated official client from a missing installation", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("default");
    let reads = 0;
    const service: DeepSeekService = {
      ...base,
      async getDeepSeekState() {
        reads += 1;
        const state = await base.getDeepSeekState();
        return reads === 1
          ? {
              ...state,
              codexInstalled: false,
              codexVersion: "0.143.0",
              codexDetectionStatus: "version_too_old",
              baselineAvailable: false,
            }
          : state;
      },
    };

    render(<CodexHeroApp service={service} />);

    expect(await screen.findByRole("heading", { name: "更新 Codex 后继续" })).toBeInTheDocument();
    expect(screen.getByText(/低于 0\.144\.0/)).toBeInTheDocument();
    expect(screen.queryByTestId("api-key-input")).not.toBeInTheDocument();

    await user.click(screen.getByTestId("redetect-codex-home"));

    expect(await screen.findByTestId("api-key-input")).toBeInTheDocument();
  });

  it("turns a failed startup read into one real retry and then continues automatically", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("default");
    let reads = 0;
    const service: DeepSeekService = {
      ...base,
      async getDeepSeekState() {
        reads += 1;
        if (reads === 1) throw new Error("private state path");
        return base.getDeepSeekState();
      },
    };

    render(<CodexHeroApp service={service} />);

    expect(await screen.findByRole("heading", { name: "无法检查本机状态" })).toBeInTheDocument();
    expect(screen.getByText("现有 Codex 配置没有被修改")).toBeInTheDocument();
    expect(document.body).not.toHaveTextContent("private state path");

    await user.click(screen.getByRole("button", { name: "重新检查本机状态" }));

    expect(await screen.findByRole("heading", { name: "选择模型，输入 Key，直接使用 Codex" })).toBeInTheDocument();
    expect(reads).toBe(2);
  });

  it("stops an indefinitely hanging startup read and offers one safe retry", async () => {
    vi.useFakeTimers();
    try {
      const base = createMockDeepSeekService("default");
      const service: DeepSeekService = {
        ...base,
        async getDeepSeekState() { return new Promise(() => undefined); },
      };

      render(<CodexHeroApp service={service} />);
      expect(screen.getByRole("heading", { name: "正在检查这台设备" })).toBeInTheDocument();

      await act(async () => { await vi.advanceTimersByTimeAsync(12_001); });

      const heading = screen.getByRole("heading", { name: "无法检查本机状态" });
      expect(heading).toBeInTheDocument();
      expect(heading.nextElementSibling).toHaveTextContent("检查时间过长，已停止等待；本机配置没有被修改。");
      expect(screen.getByRole("button", { name: "重新检查本机状态" })).toBeInTheDocument();
    } finally {
      vi.useRealTimers();
    }
  });

  it("never renders a blank page when NeedsAttention arrives without an error payload", async () => {
    const base = createMockDeepSeekService("connected");
    const service: DeepSeekService = {
      ...base,
      async getDeepSeekState() {
        const state = await base.getDeepSeekState();
        return { ...state, status: "needs_attention", error: undefined };
      },
    };

    render(<CodexHeroApp service={service} />);

    expect(await screen.findByRole("heading", { name: "配置需要你确认" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "查看脱敏诊断" })).toBeInTheDocument();
  });

  it("executes the requested Codex launch recovery instead of returning to the Key form", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("default");
    let opens = 0;
    let reads = 0;
    const service: DeepSeekService = {
      ...base,
      async getDeepSeekState() {
        reads += 1;
        const state = await base.getDeepSeekState();
        if (reads > 1) return { ...state, status: "connected", keySaved: true, baselineAvailable: true };
        return {
          ...state,
          status: "needs_attention",
          error: {
            code: "CODEX_LAUNCH_FAILED",
            message: "配置已验证，但无法启动 Codex。",
            configurationChanged: true,
            recommendedAction: "open_codex",
            diagnosticId: "DCH-LAUNCH",
          },
        };
      },
      async openCodex() {
        opens += 1;
      },
    };

    render(<CodexHeroApp service={service} />);
    await user.click(await screen.findByRole("button", { name: "确认 Codex 后重新打开" }));

    expect(opens).toBe(1);
    expect(screen.queryByTestId("api-key-input")).not.toBeInTheDocument();
    expect(await screen.findByTestId("codex-launch-notice")).toHaveTextContent("Codex 已打开。发送任意新消息即可确认 DeepSeek 连接。");
    expect(screen.getByRole("heading", { name: "DeepSeek 已接入" })).toBeInTheDocument();
  });

  it("confirms a successful Codex launch visibly instead of leaving the user guessing", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("connected");
    let opens = 0;
    const service: DeepSeekService = {
      ...base,
      async openCodex() { opens += 1; },
    };

    render(<CodexHeroApp service={service} />);
    await user.click(await screen.findByRole("button", { name: "打开 Codex" }));

    expect(opens).toBe(1);
    expect(screen.getByTestId("codex-launch-notice")).toHaveTextContent("Codex 已打开。发送任意新消息即可确认 DeepSeek 连接。");
  });

  it("downgrades a stale connected result when automatic status refresh fails", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("connected");
    let reads = 0;
    const service: DeepSeekService = {
      ...base,
      async getDeepSeekState() {
        reads += 1;
        if (reads > 1) throw new Error("private filesystem detail");
        return base.getDeepSeekState();
      },
    };
    render(<CodexHeroApp service={service} />);
    await screen.findByRole("heading", { name: "DeepSeek 已接入" });

    await user.click(screen.getByRole("button", { name: "连接状态" }));

    expect(await screen.findByText("重新验证失败，已保留上次结果。")).toBeInTheDocument();
    expect(screen.getByText("上次验证正常")).toBeInTheDocument();
    expect(document.body).not.toHaveTextContent("private filesystem detail");
  });

  it("maps Meta+W to the macOS close action and reports a redacted failure", async () => {
    const user = userEvent.setup();
    const originalPlatform = navigator.platform;
    Object.defineProperty(navigator, "platform", { configurable: true, value: "MacIntel" });
    Object.defineProperty(window, "__TAURI_INTERNALS__", { configurable: true, value: {} });
    windowMocks.emit.mockRejectedValueOnce(new Error("secret capability detail"));

    render(<CodexHeroApp service={createMockDeepSeekService("default")} />);
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "w", metaKey: true, bubbles: true, cancelable: true }));

    await waitFor(() => expect(windowMocks.emit).toHaveBeenCalledWith("codexhero://request-exit"));
    expect(screen.getByText("窗口关闭失败，请重试。")).toBeInTheDocument();
    expect(document.body).not.toHaveTextContent("secret capability detail");

    const altF4 = new KeyboardEvent("keydown", { key: "F4", altKey: true, bubbles: true, cancelable: true });
    expect(window.dispatchEvent(altF4)).toBe(true);
    expect(altF4.defaultPrevented).toBe(false);
    expect(windowMocks.emit).toHaveBeenCalledTimes(1);

    windowMocks.emit.mockResolvedValueOnce();
    await user.click(screen.getByRole("button", { name: "关闭窗口" }));
    expect(windowMocks.emit).toHaveBeenCalledTimes(2);

    Reflect.deleteProperty(window, "__TAURI_INTERNALS__");
    Object.defineProperty(navigator, "platform", { configurable: true, value: originalPlatform });
  });

  it("keeps the connect action disabled for an empty or whitespace-only Key", async () => {
    const user = userEvent.setup();
    render(<CodexHeroApp service={createMockDeepSeekService("default")} />);

    const input = await screen.findByTestId("api-key-input");
    const connect = screen.getByTestId("connect-button");
    expect(connect).toBeDisabled();

    await user.type(input, "   ");
    expect(connect).toBeDisabled();
    await user.clear(input);
    await user.type(input, "sk-local-only");
    expect(connect).toBeEnabled();
  });

  it("clears the Key immediately after submission and never renders it on success", async () => {
    const user = userEvent.setup();
    render(<CodexHeroApp service={createMockDeepSeekService("default")} />);

    const input = await screen.findByTestId("api-key-input");
    await user.type(input, "sk-super-secret-canary");
    await user.click(screen.getByTestId("connect-button"));

    expect(screen.queryByDisplayValue("sk-super-secret-canary")).not.toBeInTheDocument();
    expect(await screen.findByRole("heading", { name: "DeepSeek-V4-Flash 已接入" })).toBeInTheDocument();
    expect(screen.getByText(/配置与启动已完成/)).toBeInTheDocument();
    expect(screen.queryByText(/现在可以直接在 Codex 中使用/)).not.toBeInTheDocument();
    expect(screen.queryByText(/Codex 实际认证请求已验证/)).not.toBeInTheDocument();
    expect(document.body).not.toHaveTextContent("sk-super-secret-canary");
  });

  it("defaults to Flash but sends an explicit Pro selection through the five-command contract", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("default");
    let captured: Parameters<DeepSeekService["connectDeepSeek"]>[0] | undefined;
    const service: DeepSeekService = {
      ...base,
      async connectDeepSeek(request) {
        captured = request;
        return base.connectDeepSeek(request);
      },
    };
    render(<CodexHeroApp service={service} />);

    expect(await screen.findByRole("radio", { name: /DeepSeek-V4-Flash/ })).toBeChecked();
    await user.click(screen.getByRole("radio", { name: /DeepSeek-V4-Pro/ }));
    await user.type(screen.getByTestId("api-key-input"), "sk-pro-selection");
    await user.click(screen.getByTestId("connect-button"));

    expect(await screen.findByRole("heading", { name: "DeepSeek-V4-Pro 已接入" })).toBeInTheDocument();
    expect(captured).toEqual({ action: "connect", model: "deepseek-v4-pro", apiKey: "sk-pro-selection" });
    expect(document.body).not.toHaveTextContent("sk-pro-selection");
  });

  it("shows a returning connected state without re-displaying a saved Key", async () => {
    render(<CodexHeroApp service={createMockDeepSeekService("connected")} />);

    expect(await screen.findByRole("heading", { name: "DeepSeek 已接入" })).toBeInTheDocument();
    expect(screen.getByTestId("open-codex-button")).toBeEnabled();
    expect(screen.getByTestId("replace-key-button")).toBeEnabled();
    expect(screen.queryByTestId("api-key-input")).not.toBeInTheDocument();
  });

  it("switches from the verified current model without asking for the saved Key again", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("connected");
    let captured: Parameters<DeepSeekService["connectDeepSeek"]>[0] | undefined;
    const service: DeepSeekService = {
      ...base,
      async connectDeepSeek(request) {
        captured = request;
        return base.connectDeepSeek(request);
      },
    };
    render(<CodexHeroApp service={service} />);

    await screen.findByRole("heading", { name: "DeepSeek 已接入" });
    expect(screen.getAllByText("DeepSeek-V4-Flash")).toHaveLength(2);
    await user.click(screen.getByRole("radio", { name: /DeepSeek-V4-Pro/ }));
    expect(screen.getByText("待切换")).toBeInTheDocument();
    await user.click(screen.getByTestId("switch-model-button"));

    expect(await screen.findByRole("heading", { name: "DeepSeek-V4-Pro 已切换" })).toBeInTheDocument();
    expect(captured).toEqual({ action: "switch_model", model: "deepseek-v4-pro", apiKey: undefined });
  });

  it("returns to the verified current model when a switch fails without changing configuration", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("connected");
    const service: DeepSeekService = {
      ...base,
      async connectDeepSeek() {
        return {
          operationId: "switch-failed",
          terminalState: "RolledBack",
          configurationChanged: false,
          restartRequired: false,
          error: {
            code: "SERVICE_UNAVAILABLE",
            message: "暂时无法验证 Pro；当前模型保持不变。",
            configurationChanged: false,
            recommendedAction: "retry",
            diagnosticId: "DCH-SWITCH",
          },
        };
      },
    };
    render(<CodexHeroApp service={service} />);

    await screen.findByRole("heading", { name: "DeepSeek 已接入" });
    await user.click(screen.getByRole("radio", { name: /DeepSeek-V4-Pro/ }));
    await user.click(screen.getByTestId("switch-model-button"));

    expect(await screen.findByRole("heading", { name: "模型切换未完成" })).toBeInTheDocument();
    expect(screen.getByText("当前模型和 API Key 保持不变")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "继续使用当前模型" }));

    expect(await screen.findByRole("heading", { name: "DeepSeek 已接入" })).toBeInTheDocument();
    expect(screen.getByText("当前实际模型").nextElementSibling).toHaveTextContent("DeepSeek-V4-Flash");
    expect(screen.queryByTestId("api-key-input")).not.toBeInTheDocument();
  });

  it("replaces the Key while retaining the verified Pro model", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("connected");
    let captured: Parameters<DeepSeekService["connectDeepSeek"]>[0] | undefined;
    const service: DeepSeekService = {
      ...base,
      async getDeepSeekState() {
        return { ...(await base.getDeepSeekState()), currentModel: "deepseek-v4-pro" };
      },
      async connectDeepSeek(request) {
        captured = request;
        return base.connectDeepSeek(request);
      },
    };
    render(<CodexHeroApp service={service} />);

    await user.click(await screen.findByTestId("replace-key-button"));
    await user.type(screen.getByTestId("api-key-input"), "sk-new-pro-key");
    await user.click(screen.getByTestId("connect-button"));

    expect(await screen.findByRole("heading", { name: "API Key 已安全更换" })).toBeInTheDocument();
    expect(captured).toEqual({ action: "replace_key", model: "deepseek-v4-pro", apiKey: "sk-new-pro-key" });
    expect(document.body).not.toHaveTextContent("sk-new-pro-key");
  });

  it("keeps replacement mode after a new Key fails validation", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("connected");
    const service: DeepSeekService = {
      ...base,
      async connectDeepSeek() {
        return {
          operationId: "replace-failed",
          terminalState: "RolledBack",
          configurationChanged: false,
          restartRequired: false,
          error: {
            code: "KEY_INVALID",
            message: "新 Key 无效，当前连接保持不变。",
            configurationChanged: false,
            recommendedAction: "retry_key",
            diagnosticId: "DCH-REPLACE",
          },
        };
      },
    };
    render(<CodexHeroApp service={service} />);
    await user.click(await screen.findByTestId("replace-key-button"));
    await user.type(screen.getByTestId("api-key-input"), "sk-new-invalid");
    await user.click(screen.getByTestId("connect-button"));
    await user.click(await screen.findByRole("button", { name: "重新输入 API Key" }));

    expect(screen.getByRole("heading", { name: "更换 DeepSeek API Key" })).toBeInTheDocument();
    expect(screen.getByText("先验证新 Key，成功后再替换；失败不会影响当前连接。")).toBeInTheDocument();
    expect(document.body).not.toHaveTextContent("sk-new-invalid");
  });

  it("restores the complete safe baseline with one click", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("connected");
    const restoreDeepSeek = vi.fn(base.restoreDeepSeek);
    render(<CodexHeroApp service={{ ...base, restoreDeepSeek }} />);

    await user.click(await screen.findByTestId("restore-button"));

    expect(await screen.findByRole("heading", { name: "已恢复接入前配置" })).toBeInTheDocument();
    expect(screen.queryByTestId("restore-dialog")).not.toBeInTheDocument();
    expect(restoreDeepSeek).toHaveBeenCalledTimes(1);
    expect(restoreDeepSeek).toHaveBeenCalledWith(false);
  });

  it("locks the one-click restore action while the transaction is running", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("connected");
    let release!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    const restoreDeepSeek = vi.fn(async (confirmExternalChange: boolean) => {
      await gate;
      return base.restoreDeepSeek(confirmExternalChange);
    });
    render(<CodexHeroApp service={{ ...base, restoreDeepSeek }} />);

    const restoreButton = await screen.findByTestId("restore-button");
    await user.click(restoreButton);

    expect(await screen.findByRole("heading", { name: "正在恢复接入前配置" })).toBeInTheDocument();
    expect(screen.queryByTestId("restore-button")).not.toBeInTheDocument();
    await waitFor(() => expect(restoreDeepSeek).toHaveBeenCalledTimes(1));
    expect(restoreDeepSeek).toHaveBeenCalledTimes(1);

    await act(async () => { release(); });
    expect(await screen.findByRole("heading", { name: "已恢复接入前配置" })).toBeInTheDocument();
  });

  it("summarizes externally changed managed areas without exposing fields", async () => {
    const user = userEvent.setup();
    const base = createMockDeepSeekService("connected");
    const preview: RestorePreview = {
      canRestore: true,
      mode: "confirm_external_change",
      requiresConfirmation: true,
      configurationProtected: true,
      changeCategories: ["model", "provider"],
    };
    const restoreDeepSeek = vi.fn(base.restoreDeepSeek);
    render(<CodexHeroApp service={{ ...base, previewRestore: async () => preview, restoreDeepSeek }} />);

    await user.click(await screen.findByTestId("restore-button"));

    const summary = await screen.findByTestId("restore-change-summary");
    expect(summary).toHaveTextContent("模型选择");
    expect(summary).toHaveTextContent("DeepSeek 接入设置");
    expect(document.body).not.toHaveTextContent("model_provider");
    expect(restoreDeepSeek).not.toHaveBeenCalled();
  });

  it("requires one explicit confirmation for managed external changes", async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, "", "/?e2eState=restore-conflict");
    render(<CodexHeroApp service={createMockDeepSeekService("restore-conflict")} />);

    expect(await screen.findByRole("heading", { name: "检测到接入后的配置变化" })).toBeInTheDocument();
    expect(screen.queryByRole("radio")).not.toBeInTheDocument();
    const action = screen.getByTestId("primary-action");
    expect(action).toBeEnabled();
    expect(action).toHaveTextContent("确认并恢复接入前配置");
    await user.click(action);
    expect(await screen.findByRole("heading", { name: "已恢复接入前配置" })).toBeInTheDocument();
  });

  it("re-reads runtime state instead of claiming DeepSeek is connected when conflicts are kept", async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, "", "/?e2eState=restore-conflict");
    const base = createMockDeepSeekService("restore-conflict");
    let reads = 0;
    const service: DeepSeekService = {
      ...base,
      async getDeepSeekState() {
        reads += 1;
        if (reads === 1) return base.getDeepSeekState();
        return {
          status: "not_connected",
          codexInstalled: true,
          codexVersion: "0.144.0",
          codexDetectionStatus: "ready",
          keySaved: true,
          baselineAvailable: true,
          configStatus: "drifted",
          restartRequired: false,
        };
      },
    };
    render(<CodexHeroApp service={service} />);

    await user.click(await screen.findByRole("button", { name: "暂不恢复" }));

    expect(await screen.findByRole("heading", { name: "选择模型，输入 Key，直接使用 Codex" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "DeepSeek 已接入" })).not.toBeInTheDocument();
    expect(reads).toBe(2);
  });

  it("renders only redacted technical failure details", async () => {
    window.history.replaceState({}, "", "/?e2eState=error");
    render(<CodexHeroApp service={createMockDeepSeekService("error")} />);

    expect(await screen.findByRole("heading", { name: "API Key 验证失败" })).toBeInTheDocument();
    expect(screen.getByText("现有 Codex 配置没有被修改")).toBeInTheDocument();
    expect(screen.getByText("配置安全")).toBeInTheDocument();
    expect(screen.getByTestId("technical-details")).toHaveTextContent("敏感内容已隐藏");
    expect(document.body.textContent).not.toMatch(/sk-[A-Za-z0-9]{8,}/);
  });

  it("keeps NeedsAttention blocked and reveals diagnostics without restarting connect", async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, "", "/?e2eState=needs-attention");
    render(<CodexHeroApp service={createMockDeepSeekService("needs-attention")} />);

    expect(await screen.findByRole("heading", { name: "配置需要你确认" })).toBeInTheDocument();
    expect(screen.queryByTestId("api-key-input")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "查看脱敏诊断" }));

    expect(screen.getByTestId("technical-details")).toHaveAttribute("open");
    expect(screen.getByText(/诊断 ID：DCH-93C0D/)).toBeInTheDocument();
    expect(screen.queryByTestId("api-key-input")).not.toBeInTheDocument();
  });
});
