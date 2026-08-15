import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { CodexHeroApp } from "./App";
import "./styles.css";

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <CodexHeroApp />
  </StrictMode>,
);
