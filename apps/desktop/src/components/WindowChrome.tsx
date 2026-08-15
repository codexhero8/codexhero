import { useEffect } from "react";
import { emit } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { isTauriRuntime } from "../api";
import { CloseIcon } from "./Icons";

export const WINDOW_ACTION_ERROR_EVENT = "codexhero:window-action-error";
export const APP_EXIT_REQUEST_EVENT = "codexhero://request-exit";

function isMac() {
  return /Mac|iPhone|iPad/.test(navigator.platform || navigator.userAgent);
}

export async function windowAction(action: "minimize" | "maximize" | "close") {
  if (!isTauriRuntime()) return;
  try {
    const window = getCurrentWindow();
    if (action === "minimize") await window.minimize();
    if (action === "maximize") await window.toggleMaximize();
    if (action === "close") await emit(APP_EXIT_REQUEST_EVENT);
  } catch {
    window.dispatchEvent(new CustomEvent(WINDOW_ACTION_ERROR_EVENT, { detail: `窗口${actionLabel(action)}失败，请重试。` }));
  }
}

export function WindowChrome() {
  const mac = isMac();
  useEffect(() => {
    if (!mac) return;
    function onKeyDown(event: KeyboardEvent) {
      if (event.metaKey && !event.altKey && !event.ctrlKey && event.key.toLowerCase() === "w") {
        event.preventDefault();
        void windowAction("close");
      }
    }
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [mac]);
  return (
    <header className={`window-chrome ${mac ? "is-mac" : "is-windows"}`} data-tauri-drag-region>
      {mac ? (
        <div className="traffic-lights">
          <button type="button" className="traffic-red" aria-label="关闭窗口" onClick={() => void windowAction("close")} />
          <button type="button" className="traffic-yellow" aria-label="最小化窗口" onClick={() => void windowAction("minimize")} />
          <button type="button" className="traffic-green" aria-label="最大化窗口" onClick={() => void windowAction("maximize")} />
        </div>
      ) : null}
      <strong className="app-name">codexhero</strong>
      {!mac ? (
        <div className="window-actions">
          <button type="button" aria-label="最小化窗口" onClick={() => void windowAction("minimize")}><span>—</span></button>
          <button type="button" aria-label="最大化窗口" onClick={() => void windowAction("maximize")}><span className="window-square" /></button>
          <button type="button" aria-label="关闭窗口" onClick={() => void windowAction("close")}><CloseIcon size={23} /></button>
        </div>
      ) : null}
    </header>
  );
}

function actionLabel(action: "minimize" | "maximize" | "close") {
  return action === "minimize" ? "最小化" : action === "maximize" ? "最大化" : "关闭";
}
