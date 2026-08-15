import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  getDeepSeekService,
  type ConnectAction,
  type ConnectResult,
  type DeepSeekModel,
  type DeepSeekService,
  type DeepSeekState,
  type OperationProgress,
  type OperationStage,
  type RedactedError,
  type RestorePreview,
} from "./api";
import { getPreviewError, getPreviewName, getPreviewSelectedModel, mockConnectSuccess, mockConflictPreview, mockNeedsAttention } from "./api/mock";
import {
  ConnectedScreen,
  DefaultScreen,
  ErrorScreen,
  ProgressScreen,
  RestoreProgressScreen,
  RestoreProtectedConfirmScreen,
  RestoreSuccessScreen,
  StartupCheckScreen,
  SuccessScreen,
} from "./components/Screens";
import { Sidebar, type AppPage } from "./components/Sidebar";
import { ConnectionStatusPage, SettingsPage } from "./components/SystemPages";
import { WindowChrome, WINDOW_ACTION_ERROR_EVENT } from "./components/WindowChrome";

type View = "loading" | "default" | "progress" | "success" | "connected" | "error" | "restore-confirm" | "restore-progress" | "restore-success";

export function CodexHeroApp({ service: providedService }: { service?: DeepSeekService }) {
  const service = useMemo(() => providedService ?? getDeepSeekService(), [providedService]);
  const [view, setView] = useState<View>("loading");
  const [page, setPage] = useState<AppPage>("deepseek");
  const [runtimeState, setRuntimeState] = useState<DeepSeekState | null>(null);
  const [connectResult, setConnectResult] = useState<ConnectResult | null>(null);
  const [error, setError] = useState<RedactedError | null>(null);
  const [progress, setProgress] = useState<Partial<Record<OperationStage, OperationProgress>>>({});
  const [restorePreview, setRestorePreview] = useState<RestorePreview | null>(null);
  const [replacing, setReplacing] = useState(false);
  const [detecting, setDetecting] = useState(false);
  const [detectionMessage, setDetectionMessage] = useState("");
  const [connectionChecking, setConnectionChecking] = useState(false);
  const [restoring, setRestoring] = useState(false);
  const [connectionCheckMessage, setConnectionCheckMessage] = useState("");
  const [codexLaunchNotice, setCodexLaunchNotice] = useState("");
  const [operationKind, setOperationKind] = useState<ConnectAction>("connect");
  const [selectedModel, setSelectedModel] = useState<DeepSeekModel>("deepseek-v4-flash");
  const [windowActionError, setWindowActionError] = useState("");
  const [startupAttempt, setStartupAttempt] = useState(0);
  const resultFocusRef = useRef<HTMLElement | null>(null);
  const previousPageRef = useRef<AppPage>("deepseek");
  const restoreInFlightRef = useRef(false);

  useLayoutEffect(() => {
    if (previousPageRef.current === page) return;
    previousPageRef.current = page;
    document.querySelector<HTMLElement>(`.page-${page} h1`)?.focus({ preventScroll: true });
  }, [page]);

  useEffect(() => {
    let mounted = true;
    let unlisten: (() => void) | undefined;
    void service.onOperationProgress((event) => {
      if (!mounted) return;
      setProgress((current) => ({ ...current, [event.stage]: event }));
    }).then((release) => { unlisten = release; });
    return () => { mounted = false; unlisten?.(); };
  }, [service]);

  useEffect(() => {
    function reportWindowActionError(event: Event) {
      setWindowActionError((event as CustomEvent<string>).detail || "窗口操作失败，请重试。");
    }
    window.addEventListener(WINDOW_ACTION_ERROR_EVENT, reportWindowActionError);
    return () => window.removeEventListener(WINDOW_ACTION_ERROR_EVENT, reportWindowActionError);
  }, []);

  useEffect(() => {
    let active = true;
    void withTimeout(service.getDeepSeekState(), 12_000).then((state) => {
      if (!active) return;
      setRuntimeState(state);
      const previewSelection = import.meta.env.DEV || import.meta.env.MODE === "test" ? getPreviewSelectedModel() : null;
      if (previewSelection) setSelectedModel(previewSelection);
      else if (isDeepSeekModel(state.currentModel)) setSelectedModel(state.currentModel);
      const preview = import.meta.env.DEV || import.meta.env.MODE === "test" ? getPreviewName() : null;
      if (preview === "progress") {
        setProgress({
          detect_environment: mockProgress("detect_environment", "completed"),
          protect_configuration: mockProgress("protect_configuration", "completed"),
          validate_api_key: mockProgress("validate_api_key", "active"),
        });
        setView("progress");
      } else if (preview === "success") { setConnectResult(mockConnectSuccess); setView("success"); }
      else if (preview === "error") { setError(getPreviewError()); setView("error"); }
      else if (preview === "needs-attention") { setError(mockNeedsAttention); setView("error"); }
      else if (preview === "restore-conflict") { setRestorePreview(mockConflictPreview); setView("restore-confirm"); }
      else if (preview === "restore-progress") {
        setProgress({
          protect_current_configuration: mockProgress("protect_current_configuration", "completed"),
          restore_original_configuration: mockProgress("restore_original_configuration", "active"),
        });
        setView("restore-progress");
      }
      else if (preview === "restore-success") setView("restore-success");
      else {
        if (state.status === "connecting") {
          setProgress({ detect_environment: mockProgress("detect_environment", "active") });
          setView("progress");
        } else {
          setView(state.status === "connected" ? "connected" : state.status === "needs_attention" ? "error" : "default");
        }
        if (state.error) setError(state.error);
        else if (state.status === "needs_attention") setError(fallbackError("NeedsAttention"));
      }
    }).catch((cause) => {
      if (!active) return;
      setError(startupReadError(cause));
      setView("error");
    });
    return () => { active = false; };
  // service is stable for the app lifetime; openRestore intentionally reads it once here.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [service, startupAttempt]);

  useEffect(() => {
    if (import.meta.env.MODE !== "test") {
      window.scrollTo({ top: 0, left: 0 });
      document.querySelector<HTMLElement>(".app-main")?.scrollTo({ top: 0, left: 0 });
    }
    if (["success", "error", "restore-success"].includes(view)) {
      requestAnimationFrame(() => {
        resultFocusRef.current = document.querySelector<HTMLElement>("main section[tabindex='-1']");
        resultFocusRef.current?.focus({ preventScroll: true });
      });
    }
  }, [view]);

  const openCodex = useCallback(async (purpose: "deepseek" | "restore" = "deepseek") => {
    setCodexLaunchNotice("正在打开 Codex…");
    try {
      await service.openCodex();
      setCodexLaunchNotice(purpose === "restore"
        ? "Codex 已打开。发送任意新消息即可确认接入前配置已恢复。"
        : "Codex 已打开。发送任意新消息即可确认 DeepSeek 连接。");
      return true;
    } catch (cause) {
      setCodexLaunchNotice("");
      setError(normalizeError(cause));
      setView("error");
      return false;
    }
  }, [service]);

  const refreshConnectionState = useCallback(async () => {
    setConnectionChecking(true);
    setConnectionCheckMessage("正在重新读取本机状态…");
    try {
      const state = await service.getDeepSeekState();
      setRuntimeState(state);
      setConnectionCheckMessage(state.status === "needs_attention" ? "检测到需要处理的配置状态。" : "刚刚已重新验证。" );
    } catch {
      setConnectionCheckMessage("重新验证失败，已保留上次结果。");
    } finally {
      setConnectionChecking(false);
    }
  }, [service]);

  const navigate = useCallback((nextPage: AppPage) => {
    setCodexLaunchNotice("");
    setPage(nextPage);
    if (nextPage === "connection") void refreshConnectionState();
  }, [refreshConnectionState]);

  const redetectCodex = useCallback(async () => {
    setDetecting(true);
    setDetectionMessage("");
    try {
      const state = await service.getDeepSeekState();
      setRuntimeState(state);
      if (state.codexDetectionStatus === "ready") {
        setDetectionMessage(`检测完成：Codex ${state.codexVersion ?? "版本未知"} 可用。`);
      } else if (state.codexDetectionStatus === "version_too_old") {
        setDetectionMessage("检测完成：已找到 Codex，但版本低于 0.144.0。");
      } else {
        setDetectionMessage("检测完成：未找到 Codex CLI 或带 Codex 的 ChatGPT 官方桌面客户端。");
      }
    } catch {
      setDetectionMessage("重新检测失败，请稍后重试。");
    } finally {
      setDetecting(false);
    }
  }, [service]);

  const handleErrorAction = useCallback(() => {
    if (!error) return;
    if (operationKind === "switch_model" && !error.configurationChanged) {
      const currentModel = isDeepSeekModel(runtimeState?.currentModel)
        ? runtimeState.currentModel
        : "deepseek-v4-flash";
      setError(null);
      setConnectResult(null);
      setSelectedModel(currentModel);
      setView("connected");
      return;
    }
    if (["STATE_READ_FAILED", "STATE_READ_TIMEOUT"].includes(error.code)) {
      setError(null);
      setView("loading");
      setStartupAttempt((attempt) => attempt + 1);
      return;
    }
    if (error.recommendedAction === "retry_key") {
      retryKeyInput();
      return;
    }
    if (error.recommendedAction === "restore") {
      void openRestore();
      return;
    }
    if (error.recommendedAction === "open_codex") {
      void openCodex().then(async (opened) => {
        if (!opened) return;
        try {
          const state = await service.getDeepSeekState();
          setRuntimeState(state);
          if (state.status === "connected") {
            setError(null);
            setView("connected");
          }
        } catch {
          // The visible launch confirmation remains authoritative for this action.
        }
      });
      return;
    }
    startOver();
  // These handlers intentionally read the latest error/view state at click time.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [error, openCodex, operationKind, runtimeState?.currentModel, service]);

  async function connect(apiKey: string) {
    await runConnection(replacing ? "replace_key" : "connect", selectedModel, apiKey);
  }

  async function switchModel(model: DeepSeekModel) {
    if (model === runtimeState?.currentModel) {
      await openCodex();
      return;
    }
    setSelectedModel(model);
    await runConnection("switch_model", model);
  }

  async function runConnection(action: ConnectAction, model: DeepSeekModel, apiKey?: string) {
    setCodexLaunchNotice("");
    setOperationKind(action);
    setReplacing(false);
    setProgress({ detect_environment: mockProgress("detect_environment", "active") });
    setView("progress");
    try {
      const result = await service.connectDeepSeek({ action, model, apiKey });
      if (result.terminalState === "Committed" && result.evidence?.configurationVerified) {
        setConnectResult(result);
        const verifiedModel = isDeepSeekModel(result.evidence.model) ? result.evidence.model : model;
        setSelectedModel(verifiedModel);
        setRuntimeState((current) => current ? {
          ...current,
          status: "connected",
          keySaved: true,
          configStatus: "normal",
          currentProvider: result.evidence?.provider ?? "deepseek",
          currentModel: verifiedModel,
          restartRequired: result.restartRequired,
        } : current);
        setView("success");
        return;
      }
      setError(result.error ?? fallbackError(result.terminalState));
      setView("error");
    } catch (cause) {
      setError(normalizeError(cause));
      setView("error");
    }
  }

  async function openRestore() {
    if (restoreInFlightRef.current) return;
    restoreInFlightRef.current = true;
    setRestoring(true);
    setCodexLaunchNotice("");
    try {
      const preview = await service.previewRestore();
      if (preview.error || !preview.canRestore) {
        setError(preview.error ?? fallbackError("NeedsAttention"));
        setView("error");
        return;
      }
      if (preview.mode === "blocked") {
        setError(fallbackError("NeedsAttention"));
        setView("error");
        return;
      }
      if (preview.requiresConfirmation) {
        setRestorePreview(preview);
        setView("restore-confirm");
        return;
      }
      await performRestore(false);
    } catch (cause) {
      setError(normalizeError(cause));
      setView("error");
    } finally {
      restoreInFlightRef.current = false;
      setRestoring(false);
    }
  }

  async function confirmRestore() {
    if (restoreInFlightRef.current) return;
    restoreInFlightRef.current = true;
    setRestoring(true);
    try {
      await performRestore(true);
    } finally {
      restoreInFlightRef.current = false;
      setRestoring(false);
    }
  }

  async function performRestore(confirmExternalChange: boolean) {
    setProgress({ protect_current_configuration: mockProgress("protect_current_configuration", "active") });
    setView("restore-progress");
    try {
      const result = await service.restoreDeepSeek(confirmExternalChange);
      if (result.configurationVerified && result.keyDeleted && result.terminalState === "RolledBack") {
        setRuntimeState((current) => current ? {
          ...current,
          status: "not_connected",
          keySaved: false,
          baselineAvailable: false,
          configStatus: "normal",
          currentProvider: undefined,
          currentModel: undefined,
        } : current);
        setRestorePreview(null);
        setView("restore-success");
      } else {
        setError(result.error ?? fallbackError(result.terminalState));
        setView("error");
      }
    } catch (cause) {
      setError(normalizeError(cause));
      setView("error");
    }
  }

  async function keepCurrentConfiguration() {
    try {
      const state = await service.getDeepSeekState();
      setRuntimeState(state);
      if (state.status === "needs_attention") {
        setError(state.error ?? fallbackError("NeedsAttention"));
        setView("error");
      } else {
        setView(state.status === "connected" ? "connected" : state.status === "connecting" ? "progress" : "default");
      }
    } catch (cause) {
      setError(normalizeError(cause));
      setView("error");
    }
  }

  function startOver() {
    setCodexLaunchNotice(""); setError(null); setConnectResult(null); setReplacing(false); setOperationKind("connect"); setSelectedModel("deepseek-v4-flash"); setView("default");
  }

  function retryKeyInput() {
    setError(null);
    setConnectResult(null);
    setReplacing(operationKind === "replace_key");
    setView("default");
  }

  return (
    <div className="app-shell">
      <WindowChrome />
      <div className="app-workspace">
        <Sidebar currentPage={page} onNavigate={navigate} />
        <main className={`app-main page-${page} view-${view}`}>
          {page === "deepseek" ? (
            <>
              {view === "loading" ? <StartupCheckScreen /> : null}
              {view === "default" ? <DefaultScreen baselineAvailable={Boolean(runtimeState?.baselineAvailable)} environmentReady={Boolean(runtimeState?.codexInstalled)} environmentStatus={runtimeState?.codexDetectionStatus} environmentChecking={detecting} environmentMessage={detectionMessage} replacing={replacing} selectedModel={selectedModel} restoreBusy={restoring} onSelectModel={setSelectedModel} onRedetect={() => void redetectCodex()} onConnect={connect} onRestore={() => void openRestore()} /> : null}
              {view === "progress" ? <ProgressScreen progress={progress} operationKind={operationKind} targetModel={selectedModel} /> : null}
              {view === "success" && connectResult ? <SuccessScreen result={connectResult} operationKind={operationKind} restoreBusy={restoring} onOpenCodex={() => void openCodex()} onSwitchModel={(model) => void switchModel(model)} onRestore={() => void openRestore()} /> : null}
              {view === "connected" ? <ConnectedScreen currentModel={isDeepSeekModel(runtimeState?.currentModel) ? runtimeState.currentModel : "deepseek-v4-flash"} selectedModel={selectedModel} lastVerifiedAt={runtimeState?.lastVerifiedAt} restartRequired={Boolean(runtimeState?.restartRequired)} restoreBusy={restoring} onSelectModel={setSelectedModel} onSwitchModel={(model) => void switchModel(model)} onOpenCodex={() => void openCodex()} onReplaceKey={() => { setSelectedModel(isDeepSeekModel(runtimeState?.currentModel) ? runtimeState.currentModel : "deepseek-v4-flash"); setReplacing(true); setView("default"); }} onRestore={() => void openRestore()} /> : null}
              {view === "error" && error ? <ErrorScreen error={error} operationKind={operationKind} currentModel={isDeepSeekModel(runtimeState?.currentModel) ? runtimeState.currentModel : undefined} onAction={handleErrorAction} /> : null}
              {view === "restore-confirm" && restorePreview ? <RestoreProtectedConfirmScreen preview={restorePreview} busy={restoring} onConfirm={() => void confirmRestore()} onCancel={() => void keepCurrentConfiguration()} /> : null}
              {view === "restore-progress" ? <RestoreProgressScreen progress={progress} /> : null}
              {view === "restore-success" ? <RestoreSuccessScreen onOpenCodex={() => void openCodex("restore")} onReconnect={startOver} /> : null}
            </>
          ) : null}
          {page === "connection" ? <ConnectionStatusPage state={runtimeState} checking={connectionChecking} checkMessage={connectionCheckMessage} onRefresh={() => void refreshConnectionState()} onOpenCodex={() => void openCodex()} onReturn={() => navigate("deepseek")} /> : null}
          {page === "settings" ? <SettingsPage state={runtimeState} detecting={detecting} detectionMessage={detectionMessage} onRedetect={() => void redetectCodex()} /> : null}
        </main>
      </div>
      {codexLaunchNotice ? <div className="codex-launch-notice" data-testid="codex-launch-notice"><span aria-hidden="true">✓</span>{codexLaunchNotice}</div> : null}
      <div className="global-live-region" aria-live="polite" aria-atomic="true">{windowActionError || codexLaunchNotice || (restoring ? currentProgressMessage(progress, "正在安全恢复接入前配置") : page === "deepseek" ? view === "progress" ? currentProgressMessage(progress) : view === "error" ? error?.message : view === "success" ? "DeepSeek 配置已写入并复核，Codex 已启动；真实模型请求尚未验证" : view === "restore-success" ? "接入前配置已恢复" : "" : "")}</div>
    </div>
  );
}

function mockProgress(stage: OperationStage, status: OperationProgress["status"]): OperationProgress {
  return { operationId: "preview", stage, status, message: status === "active" ? "正在处理" : "已完成" };
}

function fallbackError(terminalState: string): RedactedError {
  return {
    code: terminalState === "NeedsAttention" ? "NEEDS_ATTENTION" : "OPERATION_FAILED",
    message: terminalState === "NeedsAttention" ? "操作需要你确认后才能继续。" : "操作未能完成，请重试。",
    configurationChanged: terminalState === "NeedsAttention",
    recommendedAction: terminalState === "NeedsAttention" ? "view_diagnostics" : "retry",
    diagnosticId: "DCH-LOCAL",
  };
}

function normalizeError(cause: unknown): RedactedError {
  if (cause && typeof cause === "object" && "code" in cause && "message" in cause) return cause as RedactedError;
  return {
    code: "UNEXPECTED_ERROR",
    message: "操作暂时无法完成，请稍后重试。",
    configurationChanged: false,
    recommendedAction: "retry",
    diagnosticId: "DCH-UNEXPECTED",
  };
}

function startupReadError(cause: unknown): RedactedError {
  const timedOut = cause instanceof Error && cause.message === "STATE_READ_TIMEOUT";
  return {
    code: timedOut ? "STATE_READ_TIMEOUT" : "STATE_READ_FAILED",
    message: timedOut ? "检查时间过长，已停止等待；本机配置没有被修改。" : "暂时无法读取 Codex 环境；本机配置没有被修改。",
    configurationChanged: false,
    recommendedAction: "retry",
    diagnosticId: timedOut ? "DCH-STATE-TIMEOUT" : "DCH-STATE-READ",
  };
}

async function withTimeout<T>(promise: Promise<T>, timeoutMs: number): Promise<T> {
  let timeout: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      promise,
      new Promise<T>((_, reject) => {
        timeout = setTimeout(() => reject(new Error("STATE_READ_TIMEOUT")), timeoutMs);
      }),
    ]);
  } finally {
    if (timeout) clearTimeout(timeout);
  }
}

function currentProgressMessage(progress: Partial<Record<OperationStage, OperationProgress>>, fallback = "正在安全接入 DeepSeek") {
  const item = Object.values(progress).find((value) => value?.status === "active");
  return item?.message ?? fallback;
}

function isDeepSeekModel(value: unknown): value is DeepSeekModel {
  return value === "deepseek-v4-flash" || value === "deepseek-v4-pro";
}
