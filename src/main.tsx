import React from "react";
import ReactDOM from "react-dom/client";
import "./i18n";
import "./styles/globals.css";
import { safeGetCurrentWindow } from "./lib/tauri-runtime";
import { applySurfaceTheme, readStoredThemeMode } from "./lib/window-sync";

import { MainApp } from "./App";
import { OverlayWindow } from "./features/overlay/OverlayWindow";
import { RecorderHudWindow } from "./features/recorder/RecorderHudWindow";
import { WebcamWindow } from "./features/recorder/WebcamWindow";
import { InputHudWindow } from "./features/recorder/InputHudWindow";
import { PinWindow } from "./features/pin/PinWindow";
import { BroadcastPopoutWindow } from "./features/broadcast/BroadcastPopoutWindow";

// Apply persisted theme immediately on boot before React paints
applySurfaceTheme(readStoredThemeMode());

function resolveWindowComponent() {
  const params = new URLSearchParams(window.location.search);
  const queryWindow = params.get("window");

  if (queryWindow === "pin") {
    const pinId = params.get("pinId") || "";
    return <PinWindow pinId={pinId} />;
  }

  const label = safeGetCurrentWindow()?.label ?? "main";

  if (label === "overlay") return <OverlayWindow />;
  if (label === "recorder-hud") return <RecorderHudWindow />;
  if (label === "webcam") return <WebcamWindow />;
  if (label === "input-hud") return <InputHudWindow />;
  if (label === "broadcast") return <BroadcastPopoutWindow />;
  if (label.startsWith("pin-")) {
    return <PinWindow pinId={label.replace(/^pin-/, "")} />;
  }

  return <MainApp />;
}

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>{resolveWindowComponent()}</React.StrictMode>
);
