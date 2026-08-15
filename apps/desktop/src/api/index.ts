import type { DeepSeekService } from "./types";
import { createMockDeepSeekService } from "./mock";
import { tauriDeepSeekService } from "./tauri";

export * from "./types";

export function isTauriRuntime() {
  return "__TAURI_INTERNALS__" in window;
}

export function getDeepSeekService(): DeepSeekService {
  if (isTauriRuntime()) return tauriDeepSeekService;
  if (import.meta.env.DEV || import.meta.env.MODE === "test") {
    return createMockDeepSeekService();
  }
  throw new Error("codexhero 必须在 Tauri 桌面环境中运行");
}
