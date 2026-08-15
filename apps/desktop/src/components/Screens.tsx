import { useId, useRef, useState, type FormEvent } from "react";
import type {
  ConnectAction,
  ConnectResult,
  DeepSeekModel,
  DeepSeekState,
  OperationProgress,
  OperationStage,
  RedactedError,
  RestorePreview,
} from "../api";
import { DeepSeekBrand } from "./Brand";
import {
  CheckIcon,
  ChevronIcon,
  ExternalIcon,
  EyeIcon,
  EyeOffIcon,
  InfoIcon,
  LockIcon,
  RefreshIcon,
  ShieldIcon,
  WarningIcon,
} from "./Icons";
import { StatusIcon } from "./StatusIcon";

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

const stageCopy: Record<OperationStage, string> = {
  detect_environment: "检查 Codex 环境",
  protect_configuration: "保护现有配置",
  validate_api_key: "验证 DeepSeek API Key",
  apply_and_verify: "写入并复核配置",
  open_codex: "打开 Codex",
  protect_current_configuration: "保护当前配置",
  restore_original_configuration: "恢复接入前配置",
  verify_restore: "复核恢复结果",
  remove_deepseek_credential: "移除 DeepSeek API Key",
};

const CODEX_INSTALL_URL = "https://chatgpt.com/zh-Hans-CN/codex/";
const CODEX_CONFIG_URL = "https://learn.chatgpt.com/docs/config-file/config-basic";
const DEEPSEEK_USAGE_URL = "https://platform.deepseek.com/usage";

export function PageIntro({ children }: { children?: React.ReactNode }) {
  return <><DeepSeekBrand />{children}</>;
}

export function StartupCheckScreen() {
  return (
    <section className="screen startup-check-screen" aria-labelledby="startup-check-title">
      <PageIntro />
      <div className="startup-scan-icon" aria-hidden="true"><ShieldIcon size={38} /><span /></div>
      <div className="state-heading compact">
        <h1 id="startup-check-title" tabIndex={-1}>正在检查这台设备</h1>
        <p>codexhero 正在确认 Codex 和配置状态。</p>
      </div>
      <div className="startup-check-card" role="status" aria-live="polite">
        <span className="tiny-spinner" aria-hidden="true" />
        <div><strong>自动检查中</strong><p>只读取本机状态，不修改配置，也不会保存 API Key。</p></div>
      </div>
      <p className="startup-check-note"><LockIcon size={18} />完成后会自动进入下一步</p>
    </section>
  );
}

export function DefaultScreen({
  baselineAvailable,
  environmentReady = false,
  environmentStatus = "not_found",
  environmentChecking = false,
  environmentMessage = "",
  replacing = false,
  selectedModel,
  restoreBusy = false,
  busy = false,
  onConnect,
  onSelectModel,
  onRedetect,
  onRestore,
}: {
  baselineAvailable: boolean;
  environmentReady?: boolean;
  environmentStatus?: DeepSeekState["codexDetectionStatus"];
  environmentChecking?: boolean;
  environmentMessage?: string;
  replacing?: boolean;
  selectedModel: DeepSeekModel;
  restoreBusy?: boolean;
  busy?: boolean;
  onConnect: (apiKey: string) => void;
  onSelectModel: (model: DeepSeekModel) => void;
  onRedetect: () => void;
  onRestore: () => void;
}) {
  const [apiKey, setApiKey] = useState("");
  const [showKey, setShowKey] = useState(false);
  const [validationError, setValidationError] = useState("");
  const inputId = useId();
  const inputRef = useRef<HTMLInputElement>(null);

  function submit(event: FormEvent) {
    event.preventDefault();
    const trimmed = apiKey.trim();
    if (!trimmed) {
      setValidationError("请输入 DeepSeek API Key");
      inputRef.current?.focus();
      return;
    }
    setValidationError("");
    onConnect(trimmed);
    setApiKey("");
    setShowKey(false);
  }

  if (!environmentReady) {
    const versionTooOld = environmentStatus === "version_too_old";
    return (
      <section className="screen default-screen prerequisite-screen" aria-labelledby="default-title">
        <div className="state-heading">
          <h1 id="default-title" tabIndex={-1}>{versionTooOld ? "更新 Codex 后继续" : "先准备好 Codex"}</h1>
          <p>{versionTooOld
            ? "已找到 Codex，但版本低于 0.144.0。更新官方客户端后重新检测即可。"
            : "未找到 Codex CLI，或带 Codex 的 ChatGPT 官方桌面客户端。安装或重新打开官方客户端后再检测。"}</p>
        </div>
        <div className="prerequisite-card" role="status">
          <span className="prerequisite-icon"><ShieldIcon size={34} /></span>
          <div>
            <strong>{versionTooOld ? "Codex 版本需要更新" : "尚未检测到 Codex"}</strong>
            <p>不会写入配置，也不会保存 API Key。</p>
          </div>
        </div>
        <button type="button" className="primary-action prerequisite-action" onClick={onRedetect} disabled={environmentChecking} data-testid="redetect-codex-home" data-primary-action="true">
          <RefreshIcon size={21} />{environmentChecking ? "正在检测…" : "重新检测 Codex"}
        </button>
        <a className="support-link prerequisite-install-link" href={CODEX_INSTALL_URL} target="_blank" rel="noreferrer">下载 ChatGPT 官方桌面客户端 <ExternalIcon size={18} /></a>
        {environmentMessage ? <p className="prerequisite-message" role="status" aria-live="polite">{environmentMessage}</p> : null}
      </section>
    );
  }

  return (
    <section className="screen default-screen">
      <div className="state-heading">
        <h1 id="default-title" tabIndex={-1}>{replacing ? "更换 DeepSeek API Key" : "选择模型，输入 Key，直接使用 Codex"}</h1>
        <p>{replacing ? "先验证新 Key，成功后再替换；失败不会影响当前连接。" : "默认推荐 Flash；之后可随时安全切换或恢复接入前配置。"}</p>
      </div>
      {!replacing ? <ModelSelector value={selectedModel} onChange={onSelectModel} mode="connect" /> : null}
      <form className="key-form" onSubmit={submit} noValidate>
        <label htmlFor={inputId}>DeepSeek API Key</label>
        <div className={`key-input ${validationError ? "is-invalid" : ""}`}>
          <input
            ref={inputRef}
            id={inputId}
            type={showKey ? "text" : "password"}
            value={apiKey}
            onChange={(event) => setApiKey(event.target.value)}
            autoComplete="off"
            spellCheck={false}
            aria-describedby={validationError ? `${inputId}-error` : `${inputId}-help`}
            aria-invalid={Boolean(validationError)}
            placeholder=""
            disabled={busy}
            data-testid="api-key-input"
          />
          <button type="button" className="show-key" onClick={() => setShowKey((value) => !value)} aria-label={showKey ? "隐藏密钥" : "临时显示密钥"}>
            {showKey ? <EyeOffIcon size={21} /> : <EyeIcon size={21} />}
            <span>{showKey ? "隐藏" : "显示"}</span>
          </button>
        </div>
        {validationError ? <p id={`${inputId}-error`} className="field-error" role="alert">{validationError}</p> : null}
        <div className="key-help" id={`${inputId}-help`}>
          <span><LockIcon size={19} />Key 只安全保存在这台设备</span>
          <a href="https://platform.deepseek.com/api_keys" target="_blank" rel="noreferrer">获取 API Key <ExternalIcon size={18} /></a>
        </div>
        <button type="submit" className="primary-action" disabled={busy || apiKey.trim().length === 0} data-testid="connect-button" data-primary-action="true">{replacing ? "验证并更换 Key" : `安全接入 ${modelShortName(selectedModel)} 并打开 Codex`}</button>
      </form>
      <div className="trust-points" aria-label="接入说明">
        <span><ShieldIcon size={29} />使用 DeepSeek 官方 Codex 接入方式</span>
        <span><ShieldIcon size={29} />{replacing ? "验证失败保留当前 Key" : "切换失败会保留当前模型"}</span>
      </div>
      {baselineAvailable ? <button className="text-action restore-entry" type="button" onClick={onRestore} disabled={restoreBusy} data-testid="restore-button">{restoreBusy ? "正在安全恢复…" : "一键恢复接入前配置"}</button> : null}
      <footer className="environment-strip">
        <span className={`environment-ready-icon ${environmentReady ? "is-ready" : ""}`}><CheckIcon size={18} /></span>
        <strong>{environmentReady ? "准备就绪" : "准备检查"}</strong>
        <span className="environment-summary">{replacing ? "验证通过后才安全替换" : "自动保护当前配置"}</span>
        <span className="environment-duration">预计不到 1 分钟</span>
      </footer>
    </section>
  );
}

export function ProgressScreen({ progress, operationKind = "connect", targetModel = "deepseek-v4-flash" }: { progress: Partial<Record<OperationStage, OperationProgress>>; operationKind?: ConnectAction; targetModel?: DeepSeekModel }) {
  const activeIndex = Math.max(0, Object.values(progress).filter(Boolean).findIndex((item) => item?.status === "active"));
  const targetName = modelDisplayName(targetModel);
  const targetShort = modelShortName(targetModel);
  return (
    <section className="screen progress-screen" aria-labelledby="progress-title">
      <div className="state-heading compact">
        <div className="progress-title-row">
          <h1 id="progress-title" tabIndex={-1}>{operationKind === "replace_key" ? "正在更换 API Key" : operationKind === "switch_model" ? `正在安全切换到 ${targetName}` : `正在安全接入 ${targetName}`}</h1>
          <span className="target-model-badge">目标模型 · {targetShort}</span>
        </div>
        <p>请保持此窗口打开，其余步骤由 codexhero 自动完成。</p>
      </div>
      <ol className="progress-card" aria-label="接入进度">
        {connectStages.map((stage, index) => {
          const stageProgress = progress[stage];
          const status = stageProgress?.status ?? (index < activeIndex ? "completed" : "pending");
          return (
            <li key={stage} className={`progress-step is-${status}`} aria-current={status === "active" ? "step" : undefined}>
              <span className="step-marker">{status === "completed" ? <CheckIcon size={22} /> : null}</span>
              <span>{stage === "apply_and_verify" ? `写入并复核 ${targetShort} 配置` : stageCopy[stage]}</span>
            </li>
          );
        })}
      </ol>
      <div className="progress-footer">
        <span className="progress-status"><span className="tiny-spinner" />{operationKind === "replace_key" ? "正在验证新 Key…" : operationKind === "switch_model" ? `正在切换到 ${targetShort}…` : "正在验证 API Key…"}</span>
        <p className="security-note"><ShieldIcon size={22} />{operationKind === "replace_key" ? "失败会保留当前 Key" : operationKind === "switch_model" ? "失败会自动恢复，当前模型不会丢失" : "失败会自动恢复，当前模型不会丢失"}</p>
      </div>
    </section>
  );
}

export function SuccessScreen({ result, operationKind = "connect", restoreBusy = false, onOpenCodex, onSwitchModel, onRestore }: { result: ConnectResult; operationKind?: ConnectAction; restoreBusy?: boolean; onOpenCodex: () => void; onSwitchModel: (model: DeepSeekModel) => void; onRestore: () => void }) {
  const evidence = result.evidence;
  const currentModel: DeepSeekModel = evidence?.model === "deepseek-v4-pro" ? "deepseek-v4-pro" : "deepseek-v4-flash";
  const alternateModel: DeepSeekModel = currentModel === "deepseek-v4-flash" ? "deepseek-v4-pro" : "deepseek-v4-flash";
  return (
    <section className="screen success-screen" aria-labelledby="success-title" tabIndex={-1}>
      <StatusIcon type="success" />
      <div className="state-heading compact">
        <h1 id="success-title" tabIndex={-1}>{operationKind === "replace_key" ? "API Key 已安全更换" : operationKind === "switch_model" ? `${modelDisplayName(currentModel)} 已切换` : `${modelDisplayName(currentModel)} 已接入`}</h1>
        <p>{evidence?.codexAuthUseVerified ? "Codex 已完成一次 DeepSeek 请求验证。" : "配置与启动已完成；请在 Codex 中发送一条新消息确认真实请求。"}</p>
      </div>
      <ul className="evidence-card">
        {evidence?.environmentProtected ? <li><span className="solid-check"><CheckIcon size={19} /></span>接入前配置已保护</li> : null}
        {evidence?.apiKeyValidated ? <li><span className="solid-check"><CheckIcon size={19} /></span>DeepSeek API Key 已验证</li> : null}
        {evidence?.configurationVerified ? <li><span className="solid-check"><CheckIcon size={19} /></span>Codex 已读取 {modelDisplayName(currentModel)}</li> : null}
        {evidence?.codexSpawned ? <li><span className="solid-check"><CheckIcon size={19} /></span>Codex 进程已打开</li> : null}
        {evidence?.codexAuthUseVerified ? <li><span className="solid-check"><CheckIcon size={19} /></span>Codex 实际认证请求已验证</li> : null}
      </ul>
      <button type="button" className="primary-action narrow-action" onClick={onOpenCodex} data-testid="open-codex-button" data-primary-action="true">打开 Codex 发送测试消息</button>
      {!evidence?.codexAuthUseVerified ? <p className="process-reload-note">真实模型请求尚未由 codexhero 验证{result.restartRequired ? "；官方客户端已在运行，请完全退出后重新打开" : ""}</p> : null}
      <button className="text-action success-switch-action" type="button" onClick={() => onSwitchModel(alternateModel)}>切换为 {modelDisplayName(alternateModel)}</button>
      <button className="text-action" type="button" onClick={onRestore} disabled={restoreBusy} data-testid="restore-button">{restoreBusy ? "正在安全恢复…" : "一键恢复接入前配置"}</button>
    </section>
  );
}

export function ConnectedScreen({ currentModel, selectedModel, lastVerifiedAt, restartRequired, restoreBusy = false, onSelectModel, onSwitchModel, onOpenCodex, onReplaceKey, onRestore }: { currentModel: DeepSeekModel; selectedModel: DeepSeekModel; lastVerifiedAt?: string | number; restartRequired: boolean; restoreBusy?: boolean; onSelectModel: (model: DeepSeekModel) => void; onSwitchModel: (model: DeepSeekModel) => void; onOpenCodex: () => void; onReplaceKey: () => void; onRestore: () => void }) {
  const pending = selectedModel !== currentModel;
  return (
    <section className="screen connected-screen" aria-labelledby="connected-title">
      <div className="connected-title"><span className="small-success"><CheckIcon size={25} /></span><h1 id="connected-title" tabIndex={-1}>DeepSeek 已接入</h1></div>
      <p className="connected-subtitle">当前配置已复核。选择模型后，codexhero 会安全切换并重新打开 Codex。</p>
      <dl className="status-card">
        <div><dt>当前实际模型</dt><dd><strong>{modelDisplayName(currentModel)}</strong><span className="verified-pill">已复核</span></dd></div>
      </dl>
      <h2 className="model-switch-heading">切换模型</h2>
      <ModelSelector value={selectedModel} current={currentModel} onChange={onSelectModel} mode="switch" />
      <button type="button" className="primary-action connected-action" onClick={() => pending ? onSwitchModel(selectedModel) : onOpenCodex()} data-testid={pending ? "switch-model-button" : "open-codex-button"} data-primary-action="true">{pending ? `切换为 ${modelShortName(selectedModel)} 并重新打开 Codex` : "打开 Codex"}</button>
      <button type="button" className="text-action secondary-link" onClick={onReplaceKey} data-testid="replace-key-button">替换 API Key</button>
      <button type="button" className="text-action restore-link" onClick={onRestore} disabled={restoreBusy} data-testid="restore-button">{restoreBusy ? "正在安全恢复…" : "一键恢复接入前配置"}</button>
      <p className="model-switch-note">{pending ? `切换完成前，当前实际模型仍是 ${modelShortName(currentModel)}；失败会自动保留 ${modelShortName(currentModel)}。` : `最近复核：${formatTimestamp(lastVerifiedAt)}${restartRequired ? " · 官方客户端正在运行，切换后需完全退出重开" : ""}`}</p>
    </section>
  );
}

function ModelSelector({ value, current, onChange, mode }: { value: DeepSeekModel; current?: DeepSeekModel; onChange: (model: DeepSeekModel) => void; mode: "connect" | "switch" }) {
  return (
    <fieldset className={`model-selector model-selector-${mode}`}>
      <legend className="sr-only">{mode === "switch" ? "选择要切换的模型" : "选择 DeepSeek 模型"}</legend>
      {(["deepseek-v4-flash", "deepseek-v4-pro"] as const).map((model) => {
        const selected = value === model;
        const isCurrent = current === model;
        return <label key={model} className={`model-choice ${selected ? "is-selected" : ""}`}>
          <input type="radio" name={`deepseek-model-${mode}`} value={model} checked={selected} onChange={() => onChange(model)} />
          <span className="model-radio" aria-hidden="true" />
          <span className="model-copy"><strong>{modelDisplayName(model)}</strong><span>{model === "deepseek-v4-flash" ? "速度更快 · 适合日常编码" : "能力更强 · 适合复杂任务"}</span></span>
          {mode === "connect" && model === "deepseek-v4-flash" ? <span className="model-badge recommended">推荐</span> : null}
          {mode === "switch" && isCurrent ? <span className="model-badge current">当前使用</span> : null}
          {mode === "switch" && selected && !isCurrent ? <span className="model-badge pending">待切换</span> : null}
        </label>;
      })}
    </fieldset>
  );
}

function modelDisplayName(model?: string) {
  return model === "deepseek-v4-pro" ? "DeepSeek-V4-Pro" : "DeepSeek-V4-Flash";
}

function modelShortName(model: DeepSeekModel) {
  return model === "deepseek-v4-pro" ? "Pro" : "Flash";
}

export function ErrorScreen({ error, operationKind = "connect", currentModel, onAction }: { error: RedactedError; operationKind?: ConnectAction; currentModel?: DeepSeekModel; onAction: () => void }) {
  const needsAttention = error.code === "ROLLBACK_INCOMPLETE" || error.recommendedAction === "view_diagnostics";
  const startupError = error.code === "STATE_READ_FAILED" || error.code === "STATE_READ_TIMEOUT";
  const safeSwitchFailure = operationKind === "switch_model" && !needsAttention && !error.configurationChanged;
  const detailsRef = useRef<HTMLDetailsElement>(null);
  const title = needsAttention ? "配置需要你确认" : startupError ? "无法检查本机状态" : safeSwitchFailure ? "模型切换未完成" : ["KEY_INVALID", "INVALID_API_KEY"].includes(error.code) ? "API Key 验证失败" : "接入 DeepSeek 失败";
  const actionLabel = safeSwitchFailure ? "继续使用当前模型" : errorActionLabel(error);
  const actionHref = errorActionHref(error);
  function revealDiagnostics() {
    if (!detailsRef.current) return;
    detailsRef.current.open = true;
    detailsRef.current.querySelector<HTMLElement>("summary")?.focus();
  }
  return (
    <section className="screen error-screen" aria-labelledby="error-title" tabIndex={-1}>
      <PageIntro />
      <div className="error-title-row">
        <StatusIcon type="error" />
        <div className="state-heading compact">
          <h1 id="error-title" tabIndex={-1}>{title}</h1>
          <p>{error.message}</p>
        </div>
      </div>
      <div className={`protection-result ${!needsAttention && !error.configurationChanged ? "is-safe" : ""}`}><ShieldIcon size={45} /><strong>{error.configurationChanged ? "配置可能已变化，自动写入已停止" : safeSwitchFailure ? "当前模型和 API Key 保持不变" : "现有 Codex 配置没有被修改"}</strong><span className={`protection-badge ${!needsAttention && !error.configurationChanged ? "is-safe" : ""}`}>{needsAttention || error.configurationChanged ? "需要处理" : "配置安全"}</span></div>
      <div className="suggestions">
        <strong>{needsAttention ? "安全处理：" : "请检查："}</strong>
        {needsAttention ? <ol><li>停止再次接入，保留当前配置和操作日志</li><li>记录下方诊断 ID，再由技术人员核对</li></ol> : startupError ? <ol><li>点击下方按钮重新检查本机状态</li><li>仍然失败时，完全退出 codexhero 后重新打开</li></ol> : safeSwitchFailure ? <ol><li>当前仍可继续使用 {modelShortName(currentModel ?? "deepseek-v4-flash")}</li><li>稍后重新选择目标模型再试</li></ol> : <ol><li>Key 是否完整，且没有多余空格</li><li>DeepSeek 账户是否可用并有足够额度</li></ol>}
      </div>
      {actionHref && !needsAttention ? (
        <a className="primary-action error-action" href={actionHref} target="_blank" rel="noreferrer" data-testid="primary-action" data-primary-action="true">{actionLabel}</a>
      ) : (
        <button type="button" className="primary-action error-action" onClick={needsAttention ? revealDiagnostics : onAction} data-testid="primary-action" data-primary-action="true">{actionLabel}</button>
      )}
      {!needsAttention && !startupError && !actionHref ? <a className="support-link" href={DEEPSEEK_USAGE_URL} target="_blank" rel="noreferrer">前往 DeepSeek 检查 <ExternalIcon size={18} /></a> : null}
      <details ref={detailsRef} className="technical-details" data-testid="technical-details"><summary><ChevronIcon size={19} />技术详情</summary><p>{error.details ?? `${error.code} · 敏感内容已隐藏`}</p><p>诊断 ID：{error.diagnosticId}</p></details>
    </section>
  );
}

export function RestoreProtectedConfirmScreen({ preview, busy = false, onConfirm, onCancel }: { preview: RestorePreview; busy?: boolean; onConfirm: () => void; onCancel: () => void }) {
  const labels = preview.changeCategories.map((category) => ({
    model: "模型选择",
    authentication: "认证方式",
    provider: "DeepSeek 接入设置",
    model_catalog: "模型目录",
  })[category]);
  return (
    <section className="screen restore-confirm-screen" aria-labelledby="restore-confirm-title" data-testid="restore-dialog">
      <div className="warning-title"><span className="conflict-title-icon"><WarningIcon size={38} /></span><h1 id="restore-confirm-title" tabIndex={-1}>检测到接入后的配置变化</h1></div>
      <p className="conflict-subtitle">为了避免静默覆盖，请确认恢复 codexhero 管理的 DeepSeek 设置。</p>
      <div className="restore-protection-card">
        <span className="restore-protection-icon"><ShieldIcon size={34} /></span>
        <div><strong>恢复前会自动保护当前配置</strong><p>确认后先创建保护快照；出现问题会自动回滚。</p></div>
      </div>
      <div className="restore-change-summary" role="note" data-testid="restore-change-summary">
        <div><InfoIcon size={22} /><strong>将恢复：</strong></div>
        <ul>{labels.map((label) => <li key={label}><CheckIcon size={17} />{label}</li>)}</ul>
      </div>
      <p className="restore-scope-note">对话、MCP、项目、审批、Agents、Skills 和其他 Codex 设置保持不变。</p>
      <button type="button" className="primary-action conflict-action" onClick={onConfirm} disabled={busy} data-testid="primary-action" data-primary-action="true">{busy ? "正在安全恢复…" : "确认并恢复接入前配置"}</button>
      <button type="button" className="text-action keep-action" onClick={onCancel} disabled={busy}>暂不恢复</button>
    </section>
  );
}

export function RestoreProgressScreen({ progress }: { progress: Partial<Record<OperationStage, OperationProgress>> }) {
  const activeIndex = Math.max(0, restoreStages.findIndex((stage) => progress[stage]?.status === "active"));
  return (
    <section className="screen progress-screen restore-progress-screen" aria-labelledby="restore-progress-title">
      <div className="state-heading compact">
        <h1 id="restore-progress-title" tabIndex={-1}>正在恢复接入前配置</h1>
        <p>请保持此窗口打开，codexhero 会自动完成并复核全部步骤。</p>
      </div>
      <ol className="progress-card" aria-label="恢复进度">
        {restoreStages.map((stage, index) => {
          const status = progress[stage]?.status ?? (index < activeIndex ? "completed" : "pending");
          return <li key={stage} className={`progress-step is-${status}`} aria-current={status === "active" ? "step" : undefined}>
            <span className="step-marker">{status === "completed" ? <CheckIcon size={22} /> : null}</span>
            <span>{stageCopy[stage]}</span>
          </li>;
        })}
      </ol>
      <div className="progress-footer">
        <span className="progress-status"><span className="tiny-spinner" />正在安全恢复…</span>
        <p className="security-note"><ShieldIcon size={22} />失败会自动回滚，不会留下半完成配置</p>
      </div>
    </section>
  );
}

export function RestoreSuccessScreen({ onOpenCodex, onReconnect }: { onOpenCodex: () => void; onReconnect: () => void }) {
  return (
    <section className="screen restore-success-screen" aria-labelledby="restore-success-title" tabIndex={-1}>
      <StatusIcon type="success" large />
      <div className="state-heading compact">
        <h1 id="restore-success-title" tabIndex={-1}>已恢复接入前配置</h1>
        <p>接入前模型与认证方式配置已经恢复。</p>
      </div>
      <ul className="restore-result-card"><li><span className="teal-check"><CheckIcon size={20} /></span>接入前模型与认证配置已恢复</li><li><span className="teal-check"><CheckIcon size={20} /></span>DeepSeek 接入设置与模型目录引用已清理</li><li><span className="teal-check"><CheckIcon size={20} /></span>ChatGPT 登录状态始终未被修改</li><li><span className="teal-check"><CheckIcon size={20} /></span>DeepSeek API Key 已从本机安全存储删除</li></ul>
      <p className="process-reload-note restore-reload-note">对话记录、MCP、项目、审批、Agents 与 Skills 保持不变</p>
      <button type="button" className="primary-action restore-success-action" onClick={onOpenCodex} data-testid="open-codex-button" data-primary-action="true">打开 Codex 使用接入前配置</button>
      <button type="button" className="text-action reconnect-action" onClick={onReconnect}>重新接入 DeepSeek</button>
    </section>
  );
}

function formatTimestamp(value?: string | number) {
  if (!value) return "尚未记录";
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  return new Intl.DateTimeFormat("zh-CN", { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }).format(date);
}

function errorActionLabel(error: RedactedError) {
  const labels: Record<string, string> = {
    QUOTA_EXHAUSTED: "检查额度并重新接入",
    QUOTA_EXCEEDED: "检查额度并重新接入",
    NETWORK_UNAVAILABLE: "检查网络后重试",
    NETWORK_UNREACHABLE: "检查网络后重试",
    RATE_LIMITED: "稍后重试",
    SERVICE_UNAVAILABLE: "稍后重试",
    DEEP_SEEK_UNAVAILABLE: "稍后重试",
    CODEX_VERSION_TOO_OLD: "升级 Codex",
    CODEX_NOT_INSTALLED: "安装 Codex",
    CONFIG_SYNTAX_INVALID: "修复 Codex 配置",
    CONFIG_SYNTAX: "修复 Codex 配置",
    CONFIG_PERMISSION_DENIED: "检查配置权限",
    PERMISSION_DENIED: "检查配置权限",
    EXTERNAL_CONFIG_CONFLICT: "确认并恢复接入前配置",
    EXTERNAL_CONFLICT: "确认并恢复接入前配置",
    SNAPSHOT_CORRUPT: "查看脱敏诊断",
    ROLLBACK_INCOMPLETE: "查看脱敏诊断",
    ROLLBACK_FAILED: "查看脱敏诊断",
    NEEDS_ATTENTION: "查看脱敏诊断",
    CODEX_LAUNCH_FAILED: "确认 Codex 后重新打开",
    STATE_READ_FAILED: "重新检查本机状态",
    STATE_READ_TIMEOUT: "重新检查本机状态",
  };
  return labels[error.code] ?? (error.recommendedAction === "retry_key" ? "重新输入 API Key" : error.recommendedAction === "restore" ? "恢复接入前配置" : error.recommendedAction === "open_codex" ? "重新打开 Codex" : "查看安全处理建议");
}

function errorActionHref(error: RedactedError) {
  if (["CODEX_NOT_INSTALLED", "CODEX_VERSION_TOO_OLD"].includes(error.code)) return CODEX_INSTALL_URL;
  if (["CONFIG_SYNTAX_INVALID", "CONFIG_SYNTAX", "CONFIG_PERMISSION_DENIED", "PERMISSION_DENIED"].includes(error.code)) return CODEX_CONFIG_URL;
  if (["QUOTA_EXHAUSTED", "QUOTA_EXCEEDED"].includes(error.code)) return DEEPSEEK_USAGE_URL;
  return undefined;
}
