import React, { Suspense, lazy } from "react";
import ReactDOM from "react-dom/client";
import "./i18n";
import "./styles/globals.css";
import { safeGetCurrentWindow } from "./lib/tauri-runtime";
import { applySurfaceTheme, readStoredThemeMode } from "./lib/window-sync";

// Code-split every window so secondary WebView2 windows never parse/retain Main/Broadcast bundles
const MainApp = lazy(() => import("./App").then((m) => ({ default: m.MainApp })));
const OverlayWindow = lazy(() =>
  import("./features/overlay/OverlayWindow").then((m) => ({ default: m.OverlayWindow }))
);
const RecorderHudWindow = lazy(() =>
  import("./features/recorder/RecorderHudWindow").then((m) => ({ default: m.RecorderHudWindow }))
);
const WebcamWindow = lazy(() =>
  import("./features/recorder/WebcamWindow").then((m) => ({ default: m.WebcamWindow }))
);
const InputHudWindow = lazy(() =>
  import("./features/recorder/InputHudWindow").then((m) => ({ default: m.InputHudWindow }))
);
const PinWindow = lazy(() =>
  import("./features/pin/PinWindow").then((m) => ({ default: m.PinWindow }))
);
const BroadcastPopoutWindow = lazy(() =>
  import("./features/broadcast/BroadcastPopoutWindow").then((m) => ({
    default: m.BroadcastPopoutWindow,
  }))
);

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
  <React.StrictMode>
    <Suspense fallback={null}>{resolveWindowComponent()}</Suspense>
  </React.StrictMode>
);
