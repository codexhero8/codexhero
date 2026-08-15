import { CheckIcon, CloseIcon, WarningIcon } from "./Icons";

export function StatusIcon({ type, large = false }: { type: "success" | "error" | "warning"; large?: boolean }) {
  return (
    <span className={`status-icon status-icon-${type} ${large ? "is-large" : ""}`} aria-hidden="true">
      {type === "success" ? <CheckIcon /> : type === "error" ? <CloseIcon /> : <WarningIcon />}
    </span>
  );
}
