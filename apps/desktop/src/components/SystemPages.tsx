import type { DeepSeekState } from "../api";
import { CheckIcon, InfoIcon, LinkIcon, RefreshIcon, ShieldIcon } from "./Icons";

const CODEX_CONFIG_DIRECTORY = "~/.codex";
const APP_VERSION = "0.1.0";

export function ConnectionStatusPage({ state, checking, checkMessage, onRefresh, onOpenCodex, onReturn }: { state: DeepSeekState | null; checking: boolean; checkMessage: string; onRefresh: () => void; onOpenCodex: () => void; onReturn: () => void }) {
  const connected = state?.status === "connected";
  const needsAttention = state?.status === "needs_attention";
  const refreshFailed = checkMessage.startsWith("重新验证失败");
  const available = Boolean(state?.codexInstalled);
  const protectedConfiguration = Boolean(state?.baselineAvailable);
  const currentModel = formatModel(state?.currentModel);
  return (
    <section className="system-page connection-status-page" aria-labelledby="connection-status-title">
      <header className="system-page-heading">
        <h1 id="connection-status-title" tabIndex={-1}>连接状态</h1>
        <p>这里显示 Codex 当前读取到的配置，不需要理解技术参数。</p>
      </header>

      <section className={`connection-health ${connected && !needsAttention ? "is-healthy" : ""}`}>
        <header>
          <span className="health-shield"><ShieldIcon size={46} /></span>
          <h2>{needsAttention ? "DeepSeek 配置需要确认" : connected ? "DeepSeek 连接正常" : "DeepSeek 尚未接入"}</h2>
          <span className={`connection-proof ${connected && !needsAttention ? "is-healthy" : ""}`}><CheckIcon size={18} />{checking ? "正在复核" : refreshFailed && connected ? "上次验证正常" : connected ? "配置已复核" : "等待接入"}</span>
        </header>
        <dl>
          <div><dt>当前实际模型</dt><dd>{connected ? currentModel : "尚未接入"}</dd></div>
          <div><dt>最近复核</dt><dd>{checking ? "正在刷新" : checkMessage || (connected ? "刚刚" : "尚未复核")}</dd></div>
        </dl>
      </section>

      <div className="connection-summary-grid">
        <section className="connection-summary-card">
          <header><span className="summary-icon codex"><LinkIcon size={25} /></span><h2>Codex 环境</h2></header>
          <dl><EvidenceRow label="版本" value={state?.codexVersion ?? "尚未检测"} dot={available ? "success" : "neutral"} /><EvidenceRow label="官方客户端" value={available ? "已检测" : "未检测到"} dot={available ? "success" : "neutral"} /></dl>
        </section>
        <section className="connection-summary-card">
          <header><span className="summary-icon security"><ShieldIcon size={25} /></span><h2>安全保护</h2></header>
          <dl><EvidenceRow label="API Key" value={state?.keySaved ? "本机安全存储" : "未保存"} dot={state?.keySaved ? "success" : "neutral"} /><EvidenceRow label="接入前配置" value={protectedConfiguration ? "已保留" : "尚未创建"} dot={protectedConfiguration ? "success" : "neutral"} /></dl>
        </section>
      </div>

      <div className="connection-actions">
        <button type="button" className="primary-action" onClick={connected ? onOpenCodex : onReturn} data-primary-action="true">{connected ? "打开 Codex 发送测试消息" : "返回 DeepSeek 接入"}</button>
        <button type="button" className="secondary-action status-refresh-button" onClick={onRefresh} disabled={checking} data-testid="refresh-connection-status"><RefreshIcon size={20} />{checking ? "正在刷新…" : "刷新本机状态"}</button>
      </div>
      <p className="connection-refresh-note"><InfoIcon size={20} />刷新只读取本机配置；不会修改模型或保存新 Key。</p>
      <p className="status-test-instruction">在 Codex 中发送一条新消息即可确认真实模型请求。</p>
      <details className="connection-technical-details"><summary>查看技术详情</summary><dl><EvidenceRow label="模型来源" value={connected ? state?.currentProvider ?? "DeepSeek" : "尚未接入"} /><EvidenceRow label="配置目录" value={CODEX_CONFIG_DIRECTORY} /><EvidenceRow label="客户端生效" value={state?.restartRequired ? "请完全退出后重新打开" : "当前配置已读取"} /></dl></details>
    </section>
  );
}

function formatModel(model?: string) {
  if (model === "deepseek-v4-pro") return "DeepSeek-V4-Pro";
  if (model === "deepseek-v4-flash") return "DeepSeek-V4-Flash";
  return model ?? "已配置，未返回模型名";
}

export function SettingsPage({ state, detecting, detectionMessage, onRedetect }: { state: DeepSeekState | null; detecting: boolean; detectionMessage: string; onRedetect: () => void }) {
  return (
    <section className="system-page settings-page" aria-labelledby="settings-title">
      <header className="system-page-heading">
        <h1 id="settings-title" tabIndex={-1}>设置</h1>
        <p>查看 Codex 环境、本地安全存储和应用信息。</p>
      </header>

      <section className="settings-card environment-settings-card" aria-labelledby="codex-environment-title">
        <h2 id="codex-environment-title">Codex 环境</h2>
        <p>codexhero 会自动识别当前设备上的 Codex。</p>
        <dl className="settings-list">
          <EvidenceRow label="安装状态" value={state?.codexInstalled ? "已检测" : "未检测到"} dot={state?.codexInstalled ? "success" : "neutral"} />
          <EvidenceRow label="Codex 版本" value={state?.codexVersion ?? "尚未检测"} />
          <EvidenceRow label="配置目录" value={CODEX_CONFIG_DIRECTORY} />
        </dl>
        <div className="settings-card-action">
          <button type="button" className="secondary-action redetect-button" onClick={onRedetect} disabled={detecting} data-testid="redetect-codex">
            <RefreshIcon size={18} />{detecting ? "正在检测…" : "重新检测 Codex 环境"}
          </button>
        </div>
        {detectionMessage ? <p className="redetect-result" role="status" aria-live="polite">{detectionMessage}</p> : null}
      </section>

      <section className="settings-card security-settings-card" aria-labelledby="security-title">
        <h2 id="security-title">安全与配置保护</h2>
        <p>敏感信息只保存在这台设备，修改配置前会自动创建快照。</p>
        <dl className="settings-list security-settings-list">
          <EvidenceRow label="DeepSeek API Key" value={state?.keySaved ? "安全存储" : "未保存"} icon="shield" tone={state?.keySaved ? "success" : "neutral"} badge />
          <EvidenceRow label="配置保护" value={state?.baselineAvailable ? "已启用" : "待接入时启用"} icon="shield" tone={state?.baselineAvailable ? "success" : "neutral"} badge />
        </dl>
        <p className="settings-footnote">API Key 不会写入 config.toml、日志或诊断文件。</p>
      </section>

      <section className="settings-card about-card" aria-labelledby="about-title">
        <h2 id="about-title">关于 codexhero</h2>
        <dl className="settings-list">
          <EvidenceRow label="当前版本" value={APP_VERSION} />
          <EvidenceRow label="支持平台" value="macOS · Windows" />
        </dl>
        <p className="settings-footnote">一键接入，并持续管理验证、换 Key 与安全恢复。</p>
      </section>
    </section>
  );
}

function EvidenceRow({ label, value, dot, icon, tone = "neutral", badge = false }: { label: string; value: string; dot?: "success" | "neutral"; icon?: "shield"; tone?: "success" | "neutral"; badge?: boolean }) {
  return (
    <div className="evidence-row">
      <dt>{icon ? <ShieldIcon size={22} /> : null}{label}</dt>
      <dd className={`${tone === "success" ? "is-success" : ""}${badge ? " is-badge" : ""}`}>{dot ? <span className={`status-dot is-${dot}`} /> : null}{value}</dd>
    </div>
  );
}
