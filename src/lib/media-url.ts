/**
 * Tauri v2 maps custom URI scheme `mincapture` to `http://mincapture.localhost/...` on Windows WebView2.
 */
const SCHEME_ORIGIN = "http://mincapture.localhost";

export function sessionFrameUrl(sessionId: string): string {
  return `${SCHEME_ORIGIN}/session/${encodeURIComponent(sessionId)}/frame.bmp?t=${Date.now()}`;
}

export function captureMediaUrl(captureId: string): string {
  return `${SCHEME_ORIGIN}/media/${encodeURIComponent(captureId)}`;
}

export function captureThumbUrl(captureId: string): string {
  return `${SCHEME_ORIGIN}/thumb/${encodeURIComponent(captureId)}`;
}

export function pinImageUrl(pinId: string): string {
  return `${SCHEME_ORIGIN}/pin/${encodeURIComponent(pinId)}`;
}

export function broadcastFrameUrl(target: "program" | "preview", seq: number): string {
  return `${SCHEME_ORIGIN}/broadcast/${target}.jpg?seq=${seq}`;
}
