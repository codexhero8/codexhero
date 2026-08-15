import type {
  ConnectResult,
  DeepSeekModel,
  DeepSeekService,
  DeepSeekState,
  OperationProgress,
  OperationStage,
  RestorePreview,
  RestoreResult,
} from "./types";

type PreviewName =
  | "loading"
  | "default"
  | "progress"
  | "success"
  | "connected"
  | "codex-missing"
  | "codex-version-too-old"
  | "error"
  | "needs-attention"
  | "restore-conflict"
  | "restore-progress"
  | "restore-success";

const connectStages: OperationStage[] = [
  "detect_environment",
  "protect_configuration",
  "validate_api_key",
  "apply_and_verify",
  "open_codex",
];

const restoreStages: OperationStage[] = [
  "protect_current_configuration",
  "restore_original_configuration",
  "verify_restore",
  "remove_deepseek_credential",
];

const baseState: DeepSeekState = {
  status: "not_connected",
  codexInstalled: true,
  codexVersion: "0.144.0",
  codexDetectionStatus: "ready",
  keySaved: false,
  baselineAvailable: true,
  configStatus: "unknown",
  restartRequired: false,
};

export function getPreviewName(): PreviewName {
  const params = new URLSearchParams(window.location.search);
  const raw = params.get("e2eState") ?? params.get("state");
  const candidate = (raw === "connecting" ? "progress" : raw) as PreviewName | null;
  return candidate ?? "default";
}

export function getPreviewError() {
  const kind = new URLSearchParams(window.location.search).get("error") ?? "invalid_key";
  return previewErrors[kind] ?? mockInvalidKey;
}

export function getPreviewCurrentModel(): DeepSeekModel {
  return new URLSearchParams(window.location.search).get("currentModel") === "pro"
    ? "deepseek-v4-pro"
    : "deepseek-v4-flash";
}

export function getPreviewSelectedModel(): DeepSeekModel | null {
  const value = new URLSearchParams(window.location.search).get("selectedModel");
  if (value === "pro") return "deepseek-v4-pro";
  if (value === "flash") return "deepseek-v4-flash";
  return null;
}

export function createMockDeepSeekService(preview = getPreviewName()): DeepSeekService {
  const subscribers = new Set<(event: OperationProgress) => void>();

  const emit = (stage: OperationStage, status: OperationProgress["status"], message: string) => {
    subscribers.forEach((subscriber) =>
      subscriber({ operationId: "preview-operation", stage, status, message }),
    );
  };

  const connectedState: DeepSeekState = {
    ...baseState,
    status: "connected",
    keySaved: true,
    configStatus: "normal",
    // Keep visual and E2E evidence deterministic; production state comes from Tauri.
    lastVerifiedAt: "2026-08-13T14:32:00+08:00",
    currentProvider: "DeepSeek",
    currentModel: getPreviewCurrentModel(),
  };

  return {
    async getDeepSeekState() {
      if (preview === "loading") return new Promise<DeepSeekState>(() => undefined);
      if (preview === "codex-missing") {
        return {
          ...baseState,
          codexInstalled: false,
          codexVersion: undefined,
          codexDetectionStatus: "not_found",
          baselineAvailable: false,
        };
      }
      if (preview === "codex-version-too-old") {
        return {
          ...baseState,
          codexInstalled: false,
          codexVersion: "0.143.0",
          codexDetectionStatus: "version_too_old",
          baselineAvailable: false,
        };
      }
      if (["connected", "restore-conflict"].includes(preview)) {
        return connectedState;
      }
      if (preview === "needs-attention") {
        return {
          ...connectedState,
          status: "needs_attention",
          error: mockNeedsAttention,
        };
      }
      return baseState;
    },
    async connectDeepSeek(request) {
      for (const stage of connectStages) {
        emit(stage, "active", stage);
        await delay(preview === "progress" ? 650 : 50);
        emit(stage, "completed", stage);
      }
      const switchFailure = new URLSearchParams(window.location.search).get("switchFailure") === "1";
      if (preview === "error" || (request.action === "switch_model" && switchFailure)) {
        return {
          operationId: "preview-operation",
          terminalState: "RolledBack",
          configurationChanged: false,
          restartRequired: false,
          error: request.action === "switch_model"
            ? failure("SERVICE_UNAVAILABLE", "目标模型暂时无法验证；当前模型保持不变。", "retry")
            : mockInvalidKey,
        };
      }
      return {
        ...mockConnectSuccess,
        evidence: { ...mockConnectSuccess.evidence!, model: request.model },
      };
    },
    async openCodex() {
      await delay(80);
    },
    async previewRestore() {
      await delay(60);
      return preview === "restore-conflict" ? mockConflictPreview : mockSafePreview;
    },
    async restoreDeepSeek(confirmExternalChange) {
      for (const stage of restoreStages) {
        emit(stage, "active", stage);
        await delay(preview === "restore-progress" ? 650 : 35);
        emit(stage, "completed", stage);
      }
      return {
        terminalState: "RolledBack",
        mode: confirmExternalChange ? "confirm_external_change" : "direct",
        configurationVerified: true,
        keyDeleted: true,
        externalChangesOverwritten: confirmExternalChange,
      };
    },
    async onOperationProgress(handler) {
      subscribers.add(handler);
      return () => subscribers.delete(handler);
    },
  };
}

export const mockInvalidKey = {
  code: "KEY_INVALID",
  message: "DeepSeek 未接受这个密钥。",
  configurationChanged: false,
  recommendedAction: "retry_key" as const,
  diagnosticId: "DCH-8F2A1",
  details: "KEY_INVALID · 请求未通过认证，敏感内容已隐藏",
};

const previewErrors: Record<string, typeof mockInvalidKey> = {
  invalid_key: mockInvalidKey,
  quota: failure("QUOTA_EXHAUSTED", "DeepSeek 账户额度不足，请先检查余额。", "retry"),
  network: failure("NETWORK_UNAVAILABLE", "网络连接失败，配置没有被修改。", "retry"),
  rate_limited: failure("RATE_LIMITED", "请求过于频繁，DeepSeek 暂时限流。", "retry"),
  service: failure("SERVICE_UNAVAILABLE", "DeepSeek 服务暂时不可用。", "retry"),
  version_too_old: failure("CODEX_VERSION_TOO_OLD", "Codex 版本过低，需要 0.144.0 或更高版本。", "retry"),
  codex_missing: failure("CODEX_NOT_INSTALLED", "未找到已安装的 Codex。", "retry"),
  config_syntax: failure("CONFIG_SYNTAX_INVALID", "config.toml 配置语法有误，尚未写入。", "retry"),
  permission: failure("CONFIG_PERMISSION_DENIED", "没有权限访问 Codex 配置。", "retry"),
  external_conflict: failure("EXTERNAL_CONFIG_CONFLICT", "检测到接入后的配置变更，需要确认后恢复。", "restore"),
  snapshot_corrupt: failure("SNAPSHOT_CORRUPT", "接入前快照已损坏，自动写入已停止。", "view_diagnostics", true),
  rollback_failed: failure("ROLLBACK_INCOMPLETE", "配置无法回滚，自动写入已停止。", "view_diagnostics", true),
  codex_launch_failed: failure("CODEX_LAUNCH_FAILED", "配置已验证，但无法启动 Codex。", "open_codex", true),
};

function failure(
  code: string,
  message: string,
  recommendedAction: typeof mockInvalidKey.recommendedAction | "retry" | "restore" | "view_diagnostics" | "open_codex",
  configurationChanged = false,
) {
  return {
    code,
    message,
    configurationChanged,
    recommendedAction,
    diagnosticId: `DCH-${code.slice(0, 6)}`,
    details: `${code} · 敏感内容已隐藏`,
  } as typeof mockInvalidKey;
}

export const mockNeedsAttention = {
  code: "ROLLBACK_INCOMPLETE",
  message: "配置未能自动恢复，需要你确认后再继续。",
  configurationChanged: true,
  recommendedAction: "view_diagnostics" as const,
  diagnosticId: "DCH-93C0D",
  details: "ROLLBACK_INCOMPLETE · 敏感路径已隐藏",
};

export const mockConnectSuccess: ConnectResult = {
  operationId: "preview-operation",
  terminalState: "Committed",
  configurationChanged: true,
  restartRequired: false,
  evidence: {
    environmentProtected: true,
    apiKeyValidated: true,
    configurationVerified: true,
    credentialHelperVerified: true,
    codexOpened: false,
    codexSpawned: true,
    codexAuthUseVerified: false,
    provider: "DeepSeek",
    model: "deepseek-v4-flash",
    verificationMethod: "config-and-process-spawn",
  },
};

export const mockSafePreview: RestorePreview = {
  canRestore: true,
  mode: "direct",
  requiresConfirmation: false,
  configurationProtected: true,
  changeCategories: [],
};

export const mockConflictPreview: RestorePreview = {
  canRestore: true,
  mode: "confirm_external_change",
  requiresConfirmation: true,
  configurationProtected: true,
  changeCategories: ["model", "authentication", "provider"],
};

function delay(ms: number) {
  return new Promise((resolve) => window.setTimeout(resolve, ms));
}

export const mockRestoreSuccess: RestoreResult = {
  terminalState: "RolledBack",
  mode: "direct",
  configurationVerified: true,
  keyDeleted: true,
  externalChangesOverwritten: false,
};
