import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { initBridge } from "./lib/bridge";
import { installInput } from "./lib/input";
import { SettingsProvider } from "./lib/settings";
import { sound } from "./lib/sound";
import "./styles.css";

installInput();
void initBridge();

window.addEventListener("pointerdown", () => sound.unlock(), { once: true });
window.addEventListener("keydown", () => sound.unlock(), { once: true });

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <SettingsProvider>
      <App />
    </SettingsProvider>
  </StrictMode>,
);
