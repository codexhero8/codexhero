import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  ConnectResult,
  DeepSeekService,
  DeepSeekState,
  OperationProgress,
  RestorePreview,
  RestoreResult,
} from "./types";

export const DEEPSEEK_PROGRESS_EVENT = "deepseek://operation-progress";

export const tauriDeepSeekService: DeepSeekService = {
  getDeepSeekState: () => invoke<DeepSeekState>("get_deepseek_state"),
  connectDeepSeek: (request) => invoke<ConnectResult>("connect_deepseek", { request }),
  openCodex: () => invoke<void>("open_codex"),
  previewRestore: () => invoke<RestorePreview>("preview_restore"),
  restoreDeepSeek: (confirmExternalChange) =>
    invoke<RestoreResult>("restore_deepseek", { confirmExternalChange }),
  onOperationProgress: async (handler) => {
    const unlisten = await listen<OperationProgress>(DEEPSEEK_PROGRESS_EVENT, (event) => {
      handler(event.payload);
    });
    return unlisten;
  },
};
