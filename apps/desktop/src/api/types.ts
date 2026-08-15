export const operationStages = [
  "detect_environment",
  "protect_configuration",
  "validate_api_key",
  "apply_and_verify",
  "open_codex",
  "protect_current_configuration",
  "restore_original_configuration",
  "verify_restore",
  "remove_deepseek_credential",
] as const;

export type OperationStage = (typeof operationStages)[number];
export type OperationStageStatus = "pending" | "active" | "completed" | "failed";
export type TerminalState = "Committed" | "RolledBack" | "NeedsAttention";
export type DeepSeekModel = "deepseek-v4-flash" | "deepseek-v4-pro";
export type ConnectAction = "connect" | "replace_key" | "switch_model";

export interface ConnectDeepSeekRequest {
  action: ConnectAction;
  model: DeepSeekModel;
  apiKey?: string;
}

export interface DeepSeekState {
  status: "not_connected" | "connecting" | "connected" | "needs_attention";
  codexInstalled: boolean;
  codexVersion?: string;
  codexDetectionStatus: "ready" | "not_found" | "version_too_old";
  keySaved: boolean;
  baselineAvailable: boolean;
  configStatus: "normal" | "drifted" | "unknown";
  lastVerifiedAt?: string | number;
  currentProvider?: string;
  currentModel?: string;
  restartRequired: boolean;
  incompleteOperation?: boolean;
  error?: RedactedError;
}

export interface OperationProgress {
  operationId: string;
  stage: OperationStage;
  status: OperationStageStatus;
  message: string;
}

export interface ConnectResult {
  operationId: string;
  terminalState: TerminalState;
  configurationChanged: boolean;
  restartRequired: boolean;
  evidence?: {
    environmentProtected: boolean;
    apiKeyValidated: boolean;
    configurationVerified: boolean;
    credentialHelperVerified?: boolean;
    codexOpened: boolean;
    codexSpawned: boolean;
    codexAuthUseVerified: boolean;
    provider?: string;
    model?: string;
    verificationMethod?: string;
  };
  error?: RedactedError;
}

export type RestoreMode = "direct" | "confirm_external_change" | "blocked";
export type RestoreChangeCategory = "model" | "authentication" | "provider" | "model_catalog";

export interface RestorePreview {
  canRestore: boolean;
  mode: RestoreMode;
  requiresConfirmation: boolean;
  configurationProtected: boolean;
  changeCategories: RestoreChangeCategory[];
  error?: RedactedError;
}

export interface RestoreResult {
  terminalState: TerminalState;
  mode: RestoreMode;
  configurationVerified: boolean;
  keyDeleted: boolean;
  externalChangesOverwritten: boolean;
  error?: RedactedError;
}

export interface RedactedError {
  code: string;
  message: string;
  configurationChanged: boolean;
  recommendedAction: "retry_key" | "retry" | "open_codex" | "restore" | "view_diagnostics";
  diagnosticId: string;
  details?: string;
}

export type Unlisten = () => void;

export interface DeepSeekService {
  getDeepSeekState(): Promise<DeepSeekState>;
  connectDeepSeek(request: ConnectDeepSeekRequest): Promise<ConnectResult>;
  openCodex(): Promise<void>;
  previewRestore(): Promise<RestorePreview>;
  restoreDeepSeek(confirmExternalChange: boolean): Promise<RestoreResult>;
  onOperationProgress(handler: (progress: OperationProgress) => void): Promise<Unlisten>;
}
