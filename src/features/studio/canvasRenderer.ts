import type {
  AnnotationItem,
  BeautifyConfig,
  BeautifyPresetId,
  CropRect,
} from "../../stores/useStudioStore";

export const BEAUTIFY_PRESETS: {
  id: BeautifyPresetId;
  label: string;
  stops: [string, string, string];
  swatch: string;
}[] = [
  {
    id: "obsidian-aurora",
    label: "Liquid Sapphire",
    stops: ["#0b1e4a", "#0e648c", "#22d3ee"],
    swatch: "linear-gradient(135deg,#0f2a6d,#0ea5e9,#22d3ee)",
  },
  {
    id: "cyber-nebula",
    label: "Deep Cyan Abyss",
    stops: ["#061120", "#0b3b54", "#0e2240"],
    swatch: "linear-gradient(135deg,#061120,#0891b2,#1d4ed8)",
  },
  {
    id: "titanium-eclipse",
    label: "Titanium Slate",
    stops: ["#0f172a", "#334155", "#0b1120"],
    swatch: "linear-gradient(135deg,#1e293b,#64748b,#0f172a)",
  },
  {
    id: "crimson-velvet",
    label: "Obsidian Violet",
    stops: ["#100b22", "#3b1d68", "#0c1428"],
    swatch: "linear-gradient(135deg,#130d2b,#6d28d9,#0f172a)",
  },
  {
    id: "pure-graphite",
    label: "Pure Graphite",
    stops: ["#111318", "#1e2430", "#090c12"],
    swatch: "linear-gradient(135deg,#111318,#333c4d,#090c12)",
  },
  {
    id: "transparent",
    label: "Transparent",
    stops: ["transparent", "transparent", "transparent"],
    swatch:
      "repeating-conic-gradient(#1f2636 0% 25%, #0c1018 0% 50%) 50% / 12px 12px",
  },
];

export interface RenderLayout {
  canvasW: number;
  canvasH: number;
  imgX: number;
  imgY: number;
  imgW: number;
  imgH: number;
  chromeH: number;
  srcX: number;
  srcY: number;
  srcW: number;
  srcH: number;
}

export type AnnotationHandle = "start" | "end" | "nw" | "ne" | "se" | "sw";

export interface BoxBounds {
  x: number;
  y: number;
  w: number;
  h: number;
}

// Reusable scratch offscreen canvases to avoid per-frame DOM allocations on blur/pixelate
let scratchBlurCanvas: HTMLCanvasElement | null = null;
let scratchPixCanvas: HTMLCanvasElement | null = null;

function getScratchCanvas(kind: "blur" | "pix", w: number, h: number): HTMLCanvasElement {
  let c = kind === "blur" ? scratchBlurCanvas : scratchPixCanvas;
  if (!c) {
    c = document.createElement("canvas");
    if (kind === "blur") scratchBlurCanvas = c;
    else scratchPixCanvas = c;
  }
  if (c.width !== w) c.width = w;
  if (c.height !== h) c.height = h;
  return c;
}

export function computeRenderLayout(
  naturalW: number,
  naturalH: number,
  beautify: BeautifyConfig,
  cropRect: CropRect | null
): RenderLayout {
  const srcX = cropRect ? Math.max(0, Math.min(naturalW - 1, Math.round(cropRect.x))) : 0;
  const srcY = cropRect ? Math.max(0, Math.min(naturalH - 1, Math.round(cropRect.y))) : 0;
  const srcW = cropRect
    ? Math.max(16, Math.min(naturalW - srcX, Math.round(cropRect.w)))
    : naturalW;
  const srcH = cropRect
    ? Math.max(16, Math.min(naturalH - srcY, Math.round(cropRect.h)))
    : naturalH;

  if (!beautify.enabled) {
    return {
      canvasW: srcW,
      canvasH: srcH,
      imgX: 0,
      imgY: 0,
      imgW: srcW,
      imgH: srcH,
      chromeH: 0,
      srcX,
      srcY,
      srcW,
      srcH,
    };
  }

  const pad = beautify.padding;
  const chromeH = beautify.windowFrame ? 34 : 0;
  let canvasW = srcW + pad * 2;
  let canvasH = srcH + chromeH + pad * 2;

  if (beautify.aspectRatio !== "auto") {
    const [rw, rh] =
      beautify.aspectRatio === "16:9"
        ? [16, 9]
        : beautify.aspectRatio === "4:3"
          ? [4, 3]
          : [1, 1];
    const targetRatio = rw / rh;
    const currentRatio = canvasW / canvasH;
    if (currentRatio < targetRatio) {
      canvasW = Math.round(canvasH * targetRatio);
    } else {
      canvasH = Math.round(canvasW / targetRatio);
    }
  }

  const cardW = srcW;
  const cardH = srcH + chromeH;
  const imgX = Math.round((canvasW - cardW) / 2);
  const imgY = Math.round((canvasH - cardH) / 2) + chromeH;

  return {
    canvasW,
    canvasH,
    imgX,
    imgY,
    imgW: srcW,
    imgH: srcH,
    chromeH,
    srcX,
    srcY,
    srcW,
    srcH,
  };
}

export function getTextMetricsBox(
  item: AnnotationItem,
  ctx?: CanvasRenderingContext2D | null
): { lines: string[]; fontSize: number; lineH: number; padX: number; padY: number; boxW: number; boxH: number } {
  const lines = (item.text || "Text").split("\n");
  const fontSize = Math.max(14, item.strokeWidth * 4 + 6);
  const lineH = Math.round(fontSize * 1.32);
  const padX = 12;
  const padY = 8;
  let maxW = 40;
  if (ctx) {
    ctx.save();
    ctx.font = `600 ${fontSize}px "Plus Jakarta Sans", "Segoe UI", sans-serif`;
    for (const ln of lines) {
      maxW = Math.max(maxW, ctx.measureText(ln || " ").width);
    }
    ctx.restore();
  } else {
    for (const ln of lines) {
      maxW = Math.max(maxW, ln.length * fontSize * 0.58);
    }
  }
  return {
    lines,
    fontSize,
    lineH,
    padX,
    padY,
    boxW: Math.round(maxW + padX * 2),
    boxH: Math.round(lines.length * lineH + padY * 2),
  };
}

export function getAnnotationBounds(
  item: AnnotationItem,
  ctx?: CanvasRenderingContext2D | null
): BoxBounds {
  if (item.type === "step") {
    const r = Math.max(15, item.strokeWidth * 2.8 + 7);
    return { x: item.x - r, y: item.y - r, w: r * 2, h: r * 2 };
  }
  if (item.type === "text") {
    const m = getTextMetricsBox(item, ctx);
    return { x: item.x, y: item.y, w: m.boxW, h: m.boxH };
  }
  if ((item.type === "pen" || item.type === "highlighter") && item.points && item.points.length > 0) {
    let minX = Infinity;
    let minY = Infinity;
    let maxX = -Infinity;
    let maxY = -Infinity;
    for (const p of item.points) {
      if (p.x < minX) minX = p.x;
      if (p.y < minY) minY = p.y;
      if (p.x > maxX) maxX = p.x;
      if (p.y > maxY) maxY = p.y;
    }
    const pad = item.type === "highlighter" ? item.strokeWidth * 2.25 : item.strokeWidth * 0.6;
    return {
      x: minX - pad,
      y: minY - pad,
      w: Math.max(8, maxX - minX + pad * 2),
      h: Math.max(8, maxY - minY + pad * 2),
    };
  }
  const rx = Math.min(item.x, item.x2);
  const ry = Math.min(item.y, item.y2);
  return {
    x: rx,
    y: ry,
    w: Math.abs(item.x2 - item.x),
    h: Math.abs(item.y2 - item.y),
  };
}

export function pointToSegmentDistance(
  px: number,
  py: number,
  x1: number,
  y1: number,
  x2: number,
  y2: number
): number {
  const dx = x2 - x1;
  const dy = y2 - y1;
  const lenSq = dx * dx + dy * dy;
  if (lenSq < 1e-6) return Math.hypot(px - x1, py - y1);
  const t = Math.max(0, Math.min(1, ((px - x1) * dx + (py - y1) * dy) / lenSq));
  return Math.hypot(px - (x1 + t * dx), py - (y1 + t * dy));
}

export function hitTestAnnotation(
  annotations: AnnotationItem[],
  x: number,
  y: number,
  ctx?: CanvasRenderingContext2D | null
): AnnotationItem | null {
  for (let i = annotations.length - 1; i >= 0; i--) {
    const a = annotations[i];
    if (a.type === "step") {
      const r = Math.max(15, a.strokeWidth * 2.8 + 7);
      if (Math.hypot(x - a.x, y - a.y) <= r + 6) return a;
      continue;
    }
    if (a.type === "arrow" || a.type === "line") {
      const tol = Math.max(12, a.strokeWidth * 1.8 + 6);
      if (pointToSegmentDistance(x, y, a.x, a.y, a.x2, a.y2) <= tol) return a;
      continue;
    }
    if (a.type === "pen" || a.type === "highlighter") {
      const pts = a.points ?? [];
      const tol =
        a.type === "highlighter"
          ? Math.max(14, a.strokeWidth * 2.5)
          : Math.max(10, a.strokeWidth + 6);
      for (let k = 0; k < pts.length - 1; k++) {
        if (pointToSegmentDistance(x, y, pts[k].x, pts[k].y, pts[k + 1].x, pts[k + 1].y) <= tol) {
          return a;
        }
      }
      if (pts.length === 1 && Math.hypot(x - pts[0].x, y - pts[0].y) <= tol) return a;
      continue;
    }
    const b = getAnnotationBounds(a, ctx);
    const pad = 8;
    if (x >= b.x - pad && x <= b.x + b.w + pad && y >= b.y - pad && y <= b.y + b.h + pad) {
      return a;
    }
  }
  return null;
}

export function getAnnotationHandles(
  item: AnnotationItem
): { handle: AnnotationHandle; x: number; y: number }[] {
  if (item.type === "arrow" || item.type === "line") {
    return [
      { handle: "start", x: item.x, y: item.y },
      { handle: "end", x: item.x2, y: item.y2 },
    ];
  }
  if (
    item.type === "rect" ||
    item.type === "ellipse" ||
    item.type === "blur" ||
    item.type === "pixelate" ||
    item.type === "redact"
  ) {
    const x1 = Math.min(item.x, item.x2);
    const y1 = Math.min(item.y, item.y2);
    const x2 = Math.max(item.x, item.x2);
    const y2 = Math.max(item.y, item.y2);
    return [
      { handle: "nw", x: x1, y: y1 },
      { handle: "ne", x: x2, y: y1 },
      { handle: "se", x: x2, y: y2 },
      { handle: "sw", x: x1, y: y2 },
    ];
  }
  return [];
}

export function hitTestHandle(
  item: AnnotationItem,
  x: number,
  y: number,
  hitRadius = 11
): AnnotationHandle | null {
  for (const h of getAnnotationHandles(item)) {
    if (Math.hypot(x - h.x, y - h.y) <= hitRadius) {
      return h.handle;
    }
  }
  return null;
}

function roundedRectPath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number
) {
  const rad = Math.max(0, Math.min(r, w / 2, h / 2));
  ctx.beginPath();
  ctx.moveTo(x + rad, y);
  ctx.arcTo(x + w, y, x + w, y + h, rad);
  ctx.arcTo(x + w, y + h, x, y + h, rad);
  ctx.arcTo(x, y + h, x, y, rad);
  ctx.arcTo(x, y, x + w, y, rad);
  ctx.closePath();
}

function drawTaperedArrow(
  ctx: CanvasRenderingContext2D,
  x1: number,
  y1: number,
  x2: number,
  y2: number,
  color: string,
  width: number
) {
  const dx = x2 - x1;
  const dy = y2 - y1;
  const len = Math.hypot(dx, dy);
  if (len < 2) return;

  const angle = Math.atan2(dy, dx);
  const headLen = Math.max(14, width * 4.2);
  const headAngle = Math.PI / 6.5;

  ctx.save();
  ctx.strokeStyle = color;
  ctx.fillStyle = color;
  ctx.lineWidth = width;
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  ctx.shadowColor = "rgba(0,0,0,0.45)";
  ctx.shadowBlur = 8;

  const sx2 = x2 - Math.cos(angle) * (headLen * 0.65);
  const sy2 = y2 - Math.sin(angle) * (headLen * 0.65);
  ctx.beginPath();
  ctx.moveTo(x1, y1);
  ctx.lineTo(sx2, sy2);
  ctx.stroke();

  ctx.beginPath();
  ctx.moveTo(x2, y2);
  ctx.lineTo(
    x2 - headLen * Math.cos(angle - headAngle),
    y2 - headLen * Math.sin(angle - headAngle)
  );
  ctx.lineTo(
    x2 - headLen * 0.72 * Math.cos(angle),
    y2 - headLen * 0.72 * Math.sin(angle)
  );
  ctx.lineTo(
    x2 - headLen * Math.cos(angle + headAngle),
    y2 - headLen * Math.sin(angle + headAngle)
  );
  ctx.closePath();
  ctx.fill();
  ctx.restore();
}

export function drawAnnotationItem(
  ctx: CanvasRenderingContext2D,
  item: AnnotationItem,
  sourceImage: HTMLImageElement,
  layout: RenderLayout,
  isSelected: boolean
) {
  // Annotations live in original uncropped image coordinates -> offset by (imgX - srcX, imgY - srcY)
  const ox = layout.imgX - layout.srcX;
  const oy = layout.imgY - layout.srcY;

  const rx = Math.min(item.x, item.x2);
  const ry = Math.min(item.y, item.y2);
  const rw = Math.abs(item.x2 - item.x);
  const rh = Math.abs(item.y2 - item.y);

  ctx.save();

  switch (item.type) {
    case "arrow": {
      drawTaperedArrow(
        ctx,
        ox + item.x,
        oy + item.y,
        ox + item.x2,
        oy + item.y2,
        item.color,
        item.strokeWidth
      );
      break;
    }
    case "line": {
      ctx.strokeStyle = item.color;
      ctx.lineWidth = item.strokeWidth;
      ctx.lineCap = "round";
      ctx.beginPath();
      ctx.moveTo(ox + item.x, oy + item.y);
      ctx.lineTo(ox + item.x2, oy + item.y2);
      ctx.stroke();
      break;
    }
    case "rect": {
      ctx.strokeStyle = item.color;
      ctx.lineWidth = item.strokeWidth;
      ctx.shadowColor = "rgba(0,0,0,0.4)";
      ctx.shadowBlur = 8;
      roundedRectPath(ctx, ox + rx, oy + ry, rw, rh, 6);
      ctx.stroke();
      break;
    }
    case "ellipse": {
      ctx.strokeStyle = item.color;
      ctx.lineWidth = item.strokeWidth;
      ctx.shadowColor = "rgba(0,0,0,0.4)";
      ctx.shadowBlur = 8;
      ctx.beginPath();
      ctx.ellipse(
        ox + rx + rw / 2,
        oy + ry + rh / 2,
        Math.max(1, rw / 2),
        Math.max(1, rh / 2),
        0,
        0,
        Math.PI * 2
      );
      ctx.stroke();
      break;
    }
    case "pen":
    case "highlighter": {
      const pts = item.points ?? [];
      if (pts.length > 1) {
        ctx.strokeStyle = item.color;
        ctx.lineWidth =
          item.type === "highlighter" ? item.strokeWidth * 4.5 : item.strokeWidth;
        ctx.lineCap = "round";
        ctx.lineJoin = "round";
        if (item.type === "highlighter") {
          ctx.globalAlpha = 0.34;
        }
        ctx.beginPath();
        ctx.moveTo(ox + pts[0].x, oy + pts[0].y);
        for (let i = 1; i < pts.length - 1; i++) {
          const midX = (pts[i].x + pts[i + 1].x) / 2;
          const midY = (pts[i].y + pts[i + 1].y) / 2;
          ctx.quadraticCurveTo(ox + pts[i].x, oy + pts[i].y, ox + midX, oy + midY);
        }
        const last = pts[pts.length - 1];
        ctx.lineTo(ox + last.x, oy + last.y);
        ctx.stroke();
      }
      break;
    }
    case "text": {
      const m = getTextMetricsBox(item, ctx);
      ctx.font = `600 ${m.fontSize}px "Plus Jakarta Sans", "Segoe UI", sans-serif`;

      ctx.fillStyle = "rgba(10, 12, 18, 0.86)";
      ctx.strokeStyle = item.color;
      ctx.lineWidth = 1.6;
      ctx.shadowColor = "rgba(0,0,0,0.5)";
      ctx.shadowBlur = 12;
      roundedRectPath(ctx, ox + item.x, oy + item.y, m.boxW, m.boxH, 9);
      ctx.fill();
      ctx.stroke();

      ctx.shadowBlur = 0;
      ctx.fillStyle = "#f4f6fb";
      ctx.textBaseline = "top";
      m.lines.forEach((ln, idx) => {
        ctx.fillText(ln, ox + item.x + m.padX, oy + item.y + m.padY + idx * m.lineH);
      });
      break;
    }
    case "step": {
      const num = String(item.stepNumber ?? 1);
      const radius = Math.max(15, item.strokeWidth * 2.8 + 7);
      ctx.shadowColor = "rgba(0,0,0,0.55)";
      ctx.shadowBlur = 12;
      ctx.fillStyle = item.color;
      ctx.beginPath();
      ctx.arc(ox + item.x, oy + item.y, radius, 0, Math.PI * 2);
      ctx.fill();

      ctx.lineWidth = 2;
      ctx.strokeStyle = "rgba(255,255,255,0.85)";
      ctx.stroke();

      ctx.shadowBlur = 0;
      ctx.fillStyle = "#ffffff";
      ctx.font = `700 ${Math.round(radius * 1.05)}px "JetBrains Mono", monospace`;
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(num, ox + item.x, oy + item.y + 0.5);
      break;
    }
    case "blur": {
      if (rw > 4 && rh > 4) {
        // Fast ROI-only blur scaled by strokeWidth (avoids filtering entire 4K source image)
        const blurPx = Math.max(6, Math.min(30, Math.round(item.strokeWidth * 2.6 + 2)));
        const pad = blurPx * 2;
        const sx = Math.max(0, Math.floor(rx - pad));
        const sy = Math.max(0, Math.floor(ry - pad));
        const sx2 = Math.min(sourceImage.naturalWidth, Math.ceil(rx + rw + pad));
        const sy2 = Math.min(sourceImage.naturalHeight, Math.ceil(ry + rh + pad));
        const sw = Math.max(1, sx2 - sx);
        const sh = Math.max(1, sy2 - sy);

        const tmp = getScratchCanvas("blur", sw, sh);
        const tctx = tmp.getContext("2d");
        if (tctx) {
          tctx.clearRect(0, 0, sw, sh);
          tctx.filter = `blur(${blurPx}px)`;
          tctx.drawImage(sourceImage, sx, sy, sw, sh, 0, 0, sw, sh);
          tctx.filter = "none";

          ctx.save();
          roundedRectPath(ctx, ox + rx, oy + ry, rw, rh, 6);
          ctx.clip();
          ctx.drawImage(tmp, 0, 0, sw, sh, ox + sx, oy + sy, sw, sh);
          ctx.restore();
        }
      }
      break;
    }
    case "pixelate": {
      if (rw > 4 && rh > 4) {
        const clampedX = Math.max(0, Math.min(sourceImage.naturalWidth - 1, Math.floor(rx)));
        const clampedY = Math.max(0, Math.min(sourceImage.naturalHeight - 1, Math.floor(ry)));
        const clampedW = Math.max(1, Math.min(sourceImage.naturalWidth - clampedX, Math.ceil(rw)));
        const clampedH = Math.max(1, Math.min(sourceImage.naturalHeight - clampedY, Math.ceil(rh)));

        const block = Math.max(6, Math.round(item.strokeWidth * 2.5));
        const sw = Math.max(2, Math.round(clampedW / block));
        const sh = Math.max(2, Math.round(clampedH / block));
        const tmp = getScratchCanvas("pix", sw, sh);
        const tctx = tmp.getContext("2d");
        if (tctx) {
          tctx.imageSmoothingEnabled = true;
          tctx.clearRect(0, 0, sw, sh);
          tctx.drawImage(
            sourceImage,
            clampedX,
            clampedY,
            clampedW,
            clampedH,
            0,
            0,
            sw,
            sh
          );
          ctx.save();
          ctx.imageSmoothingEnabled = false;
          roundedRectPath(ctx, ox + rx, oy + ry, rw, rh, 4);
          ctx.clip();
          ctx.drawImage(
            tmp,
            0,
            0,
            sw,
            sh,
            ox + clampedX,
            oy + clampedY,
            clampedW,
            clampedH
          );
          ctx.restore();
        }
      }
      break;
    }
    case "redact": {
      if (rw > 2 && rh > 2) {
        ctx.fillStyle = "#06070a";
        roundedRectPath(ctx, ox + rx, oy + ry, rw, rh, 4);
        ctx.fill();
        ctx.strokeStyle = "rgba(255,255,255,0.12)";
        ctx.lineWidth = 1;
        ctx.stroke();
      }
      break;
    }
  }

  if (isSelected) {
    const bounds = getAnnotationBounds(item, ctx);
    ctx.setLineDash([5, 4]);
    ctx.strokeStyle = "#e2c285";
    ctx.lineWidth = 1.5;
    ctx.strokeRect(ox + bounds.x - 6, oy + bounds.y - 6, bounds.w + 12, bounds.h + 12);
    ctx.setLineDash([]);

    // Draw interactive corner / endpoint resize handles
    for (const h of getAnnotationHandles(item)) {
      ctx.fillStyle = "#090d16";
      ctx.strokeStyle = "#22d3ee";
      ctx.lineWidth = 2;
      ctx.beginPath();
      ctx.arc(ox + h.x, oy + h.y, 5.5, 0, Math.PI * 2);
      ctx.fill();
      ctx.stroke();
    }
  }

  ctx.restore();
}

export function renderStudioCanvas(
  canvas: HTMLCanvasElement,
  sourceImage: HTMLImageElement,
  annotations: AnnotationItem[],
  draftItem: AnnotationItem | null,
  beautify: BeautifyConfig,
  cropRect: CropRect | null,
  selectedId: string | null,
  pendingCrop: { x: number; y: number; x2: number; y2: number } | null = null
): RenderLayout {
  const layout = computeRenderLayout(
    sourceImage.naturalWidth,
    sourceImage.naturalHeight,
    beautify,
    cropRect
  );

  canvas.width = layout.canvasW;
  canvas.height = layout.canvasH;
  const ctx = canvas.getContext("2d");
  if (!ctx) return layout;

  ctx.clearRect(0, 0, layout.canvasW, layout.canvasH);

  // 1. Optional Beautify Backdrop
  if (beautify.enabled && beautify.preset !== "transparent") {
    const preset =
      BEAUTIFY_PRESETS.find((p) => p.id === beautify.preset) ?? BEAUTIFY_PRESETS[0];
    const grad = ctx.createLinearGradient(0, 0, layout.canvasW, layout.canvasH);
    grad.addColorStop(0, preset.stops[0]);
    grad.addColorStop(0.5, preset.stops[1]);
    grad.addColorStop(1, preset.stops[2]);
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, layout.canvasW, layout.canvasH);

    // Accent-aware subtle ambient radial sheen
    let accentRgb = "34, 211, 238";
    try {
      const cssRgb = getComputedStyle(document.documentElement)
        .getPropertyValue("--accent-primary-rgb")
        .trim();
      if (cssRgb) accentRgb = cssRgb;
    } catch {
      // Fallback for non-DOM unit tests
    }

    const rad = ctx.createRadialGradient(
      layout.canvasW * 0.25,
      layout.canvasH * 0.15,
      20,
      layout.canvasW * 0.25,
      layout.canvasH * 0.15,
      Math.max(layout.canvasW, layout.canvasH) * 0.7
    );
    rad.addColorStop(0, `rgba(${accentRgb}, 0.2)`);
    rad.addColorStop(1, "rgba(0, 0, 0, 0)");
    ctx.fillStyle = rad;
    ctx.fillRect(0, 0, layout.canvasW, layout.canvasH);
  }

  // 2. Framed Screenshot Card
  const cardX = layout.imgX;
  const cardY = layout.imgY - layout.chromeH;
  const cardW = layout.imgW;
  const cardH = layout.imgH + layout.chromeH;
  const radius = beautify.enabled ? beautify.borderRadius : 0;

  if (beautify.enabled && beautify.shadow > 0) {
    ctx.save();
    ctx.shadowColor = `rgba(0, 0, 0, ${(beautify.shadow / 100) * 0.78})`;
    ctx.shadowBlur = Math.round(beautify.shadow * 0.85);
    ctx.shadowOffsetY = Math.round(beautify.shadow * 0.28);
    ctx.fillStyle = "#090b12";
    roundedRectPath(ctx, cardX, cardY, cardW, cardH, radius);
    ctx.fill();
    ctx.restore();
  }

  ctx.save();
  if (radius > 0) {
    roundedRectPath(ctx, cardX, cardY, cardW, cardH, radius);
    ctx.clip();
  }

  if (beautify.enabled && beautify.windowFrame) {
    ctx.fillStyle = "#121521";
    ctx.fillRect(cardX, cardY, cardW, layout.chromeH);
    const dotColors = ["#f43f5e", "#e2c285", "#10b981"];
    dotColors.forEach((c, idx) => {
      ctx.fillStyle = c;
      ctx.beginPath();
      ctx.arc(cardX + 18 + idx * 16, cardY + layout.chromeH / 2, 4.5, 0, Math.PI * 2);
      ctx.fill();
    });
    ctx.fillStyle = "rgba(255,255,255,0.06)";
    ctx.fillRect(cardX, cardY + layout.chromeH - 1, cardW, 1);
  }

  // Base Screenshot Pixels
  ctx.drawImage(
    sourceImage,
    layout.srcX,
    layout.srcY,
    layout.srcW,
    layout.srcH,
    layout.imgX,
    layout.imgY,
    layout.imgW,
    layout.imgH
  );

  // Clip annotations strictly to screenshot region so strokes don't overlap window chrome
  ctx.save();
  ctx.beginPath();
  ctx.rect(layout.imgX, layout.imgY, layout.imgW, layout.imgH);
  ctx.clip();

  for (const item of annotations) {
    drawAnnotationItem(ctx, item, sourceImage, layout, item.id === selectedId);
  }
  if (draftItem) {
    drawAnnotationItem(ctx, draftItem, sourceImage, layout, false);
  }
  ctx.restore();

  // Live Interactive Crop Marquee Preview
  if (pendingCrop) {
    const ox = layout.imgX - layout.srcX;
    const oy = layout.imgY - layout.srcY;
    const cx = ox + Math.min(pendingCrop.x, pendingCrop.x2);
    const cy = oy + Math.min(pendingCrop.y, pendingCrop.y2);
    const cw = Math.abs(pendingCrop.x2 - pendingCrop.x);
    const ch = Math.abs(pendingCrop.y2 - pendingCrop.y);

    ctx.save();
    ctx.fillStyle = "rgba(4, 6, 12, 0.62)";
    ctx.beginPath();
    ctx.rect(layout.imgX, layout.imgY, layout.imgW, layout.imgH);
    ctx.rect(cx, cy, cw, ch);
    ctx.fill("evenodd");

    ctx.strokeStyle = "#22d3ee";
    ctx.lineWidth = 2;
    ctx.setLineDash([6, 4]);
    ctx.strokeRect(cx, cy, cw, ch);
    ctx.setLineDash([]);

    if (cw > 24 && ch > 24) {
      const dimLabel = `${Math.round(cw)} × ${Math.round(ch)}`;
      ctx.font = '600 12px "JetBrains Mono", monospace';
      const tw = ctx.measureText(dimLabel).width + 14;
      const pillY = Math.max(layout.imgY + 6, cy - 26);
      ctx.fillStyle = "rgba(6, 10, 18, 0.9)";
      roundedRectPath(ctx, cx, pillY, tw, 22, 6);
      ctx.fill();
      ctx.fillStyle = "#67e8f9";
      ctx.textBaseline = "middle";
      ctx.fillText(dimLabel, cx + 7, pillY + 11);
    }
    ctx.restore();
  }

  ctx.restore();

  // Hairline specular rim around beautified card
  if (beautify.enabled) {
    ctx.save();
    roundedRectPath(ctx, cardX + 0.5, cardY + 0.5, cardW - 1, cardH - 1, radius);
    ctx.strokeStyle = "rgba(255,255,255,0.18)";
    ctx.lineWidth = 1;
    ctx.stroke();
    ctx.restore();
  }

  return layout;
}
