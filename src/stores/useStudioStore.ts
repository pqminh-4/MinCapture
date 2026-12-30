import { create } from "zustand";

export type StudioTool =
  | "select"
  | "arrow"
  | "rect"
  | "ellipse"
  | "line"
  | "pen"
  | "highlighter"
  | "text"
  | "step"
  | "blur"
  | "pixelate"
  | "redact"
  | "crop";

export type BeautifyPresetId =
  | "obsidian-aurora"
  | "titanium-eclipse"
  | "cyber-nebula"
  | "crimson-velvet"
  | "pure-graphite"
  | "transparent";

export interface Point {
  x: number;
  y: number;
}

export interface AnnotationItem {
  id: string;
  type: Exclude<StudioTool, "select" | "crop">;
  color: string;
  strokeWidth: number;
  x: number;
  y: number;
  x2: number;
  y2: number;
  points?: Point[];
  text?: string;
  stepNumber?: number;
}

export interface BeautifyConfig {
  enabled: boolean;
  preset: BeautifyPresetId;
  padding: number;
  borderRadius: number;
  shadow: number;
  windowFrame: boolean;
  aspectRatio: "auto" | "16:9" | "4:3" | "1:1";
}

export interface CropRect {
  x: number;
  y: number;
  w: number;
  h: number;
}

export interface StudioSnapshot {
  annotations: AnnotationItem[];
  cropRect: CropRect | null;
  nextStep: number;
}

interface StudioStore {
  loadedCaptureId: string | null;
  tool: StudioTool;
  color: string;
  strokeWidth: number;
  annotations: AnnotationItem[];
  selectedId: string | null;
  cropRect: CropRect | null;
  past: StudioSnapshot[];
  future: StudioSnapshot[];
  nextStep: number;
  beautify: BeautifyConfig;

  setTool: (tool: StudioTool) => void;
  setColor: (color: string) => void;
  setStrokeWidth: (w: number) => void;
  setSelectedId: (id: string | null) => void;
  setCropRect: (rect: CropRect | null) => void;
  updateBeautify: (partial: Partial<BeautifyConfig>) => void;

  commitHistorySnapshot: () => void;
  pushAnnotation: (item: AnnotationItem) => void;
  updateAnnotation: (
    id: string,
    partial: Partial<AnnotationItem>,
    recordHistory?: boolean
  ) => void;
  moveAnnotation: (id: string, dx: number, dy: number) => void;
  deleteAnnotation: (id: string) => void;
  undo: () => void;
  redo: () => void;
  clearAll: () => void;
  resetForNewCapture: (captureId?: string | null) => void;
}

const DEFAULT_BEAUTIFY: BeautifyConfig = {
  enabled: false,
  preset: "obsidian-aurora",
  padding: 56,
  borderRadius: 16,
  shadow: 65,
  windowFrame: true,
  aspectRatio: "auto",
};

function takeSnapshot(s: Pick<StudioStore, "annotations" | "cropRect" | "nextStep">): StudioSnapshot {
  return {
    annotations: s.annotations.map((a) => ({
      ...a,
      points: a.points ? a.points.map((p) => ({ ...p })) : undefined,
    })),
    cropRect: s.cropRect ? { ...s.cropRect } : null,
    nextStep: s.nextStep,
  };
}

export const useStudioStore = create<StudioStore>((set) => ({
  loadedCaptureId: null,
  tool: "arrow",
  color: "#d4455d",
  strokeWidth: 4,
  annotations: [],
  selectedId: null,
  cropRect: null,
  past: [],
  future: [],
  nextStep: 1,
  beautify: { ...DEFAULT_BEAUTIFY },

  setTool: (tool) => set({ tool }),
  setColor: (color) =>
    set((s) => {
      if (!s.selectedId) return { color };
      return {
        color,
        past: [...s.past.slice(-59), takeSnapshot(s)],
        future: [],
        annotations: s.annotations.map((a) =>
          a.id === s.selectedId ? { ...a, color } : a
        ),
      };
    }),
  setStrokeWidth: (strokeWidth) =>
    set((s) => {
      if (!s.selectedId) return { strokeWidth };
      return {
        strokeWidth,
        annotations: s.annotations.map((a) =>
          a.id === s.selectedId ? { ...a, strokeWidth } : a
        ),
      };
    }),
  setSelectedId: (selectedId) => set({ selectedId }),
  setCropRect: (cropRect) =>
    set((s) => ({
      past: [...s.past.slice(-59), takeSnapshot(s)],
      future: [],
      cropRect,
    })),
  updateBeautify: (partial) =>
    set((s) => ({ beautify: { ...s.beautify, ...partial } })),

  commitHistorySnapshot: () =>
    set((s) => ({
      past: [...s.past.slice(-59), takeSnapshot(s)],
      future: [],
    })),

  pushAnnotation: (item) =>
    set((s) => {
      const nextStep =
        item.type === "step"
          ? Math.max(s.nextStep + 1, (item.stepNumber ?? 0) + 1)
          : s.nextStep;
      return {
        past: [...s.past.slice(-59), takeSnapshot(s)],
        future: [],
        annotations: [...s.annotations, item],
        nextStep,
      };
    }),

  updateAnnotation: (id, partial, recordHistory = false) =>
    set((s) => ({
      past: recordHistory ? [...s.past.slice(-59), takeSnapshot(s)] : s.past,
      future: recordHistory ? [] : s.future,
      annotations: s.annotations.map((a) => (a.id === id ? { ...a, ...partial } : a)),
    })),

  moveAnnotation: (id, dx, dy) =>
    set((s) => ({
      annotations: s.annotations.map((a) => {
        if (a.id !== id) return a;
        return {
          ...a,
          x: a.x + dx,
          y: a.y + dy,
          x2: a.x2 + dx,
          y2: a.y2 + dy,
          points: a.points?.map((p) => ({ x: p.x + dx, y: p.y + dy })),
        };
      }),
    })),

  deleteAnnotation: (id) =>
    set((s) => ({
      past: [...s.past.slice(-59), takeSnapshot(s)],
      future: [],
      annotations: s.annotations.filter((a) => a.id !== id),
      selectedId: s.selectedId === id ? null : s.selectedId,
    })),

  undo: () =>
    set((s) => {
      if (s.past.length === 0) return s;
      const previous = s.past[s.past.length - 1];
      return {
        past: s.past.slice(0, -1),
        future: [takeSnapshot(s), ...s.future],
        annotations: previous.annotations,
        cropRect: previous.cropRect,
        nextStep: previous.nextStep,
        selectedId: null,
      };
    }),

  redo: () =>
    set((s) => {
      if (s.future.length === 0) return s;
      const next = s.future[0];
      return {
        past: [...s.past, takeSnapshot(s)],
        future: s.future.slice(1),
        annotations: next.annotations,
        cropRect: next.cropRect,
        nextStep: next.nextStep,
        selectedId: null,
      };
    }),

  clearAll: () =>
    set((s) => {
      if (s.annotations.length === 0 && !s.cropRect) return s;
      return {
        past: [...s.past.slice(-59), takeSnapshot(s)],
        future: [],
        annotations: [],
        cropRect: null,
        selectedId: null,
        nextStep: 1,
      };
    }),

  resetForNewCapture: (captureId = null) =>
    set({
      loadedCaptureId: captureId,
      annotations: [],
      selectedId: null,
      cropRect: null,
      past: [],
      future: [],
      nextStep: 1,
      beautify: { ...DEFAULT_BEAUTIFY },
    }),
}));
