import React from "react";
import ReactDOM from "react-dom/client";
import { getCurrentWindow } from "@tauri-apps/api/window";
import "./i18n";
import "./styles/globals.css";

import { MainApp } from "./App";
import { OverlayWindow } from "./features/overlay/OverlayWindow";
import { RecorderHudWindow } from "./features/recorder/RecorderHudWindow";
import { WebcamWindow } from "./features/recorder/WebcamWindow";
import { InputHudWindow } from "./features/recorder/InputHudWindow";
import { PinWindow } from "./features/pin/PinWindow";
import { BroadcastPopoutWindow } from "./features/broadcast/BroadcastPopoutWindow";

function resolveWindowComponent() {
  const params = new URLSearchParams(window.location.search);
  const queryWindow = params.get("window");

  if (queryWindow === "pin") {
    const pinId = params.get("pinId") || "";
    return <PinWindow pinId={pinId} />;
  }

  let label = "main";
  try {
    label = getCurrentWindow().label;
  } catch {
    label = "main";
  }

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
