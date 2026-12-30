import { describe, it, expect, beforeEach } from "vitest";
import { useStudioStore } from "./useStudioStore";

describe("useStudioStore", () => {
  beforeEach(() => {
    useStudioStore.getState().resetForNewCapture();
  });

  it("tracks undo/redo stack and auto-increments step badges", () => {
    const store = useStudioStore.getState();

    store.pushAnnotation({
      id: "a1",
      type: "arrow",
      color: "#8b5cf6",
      strokeWidth: 4,
      x: 10,
      y: 10,
      x2: 120,
      y2: 80,
    });
    store.pushAnnotation({
      id: "s1",
      type: "step",
      color: "#e2c285",
      strokeWidth: 4,
      x: 200,
      y: 150,
      x2: 200,
      y2: 150,
      stepNumber: 1,
    });

    expect(useStudioStore.getState().annotations).toHaveLength(2);
    expect(useStudioStore.getState().nextStep).toBe(2);

    useStudioStore.getState().undo();
    expect(useStudioStore.getState().annotations).toHaveLength(1);
    expect(useStudioStore.getState().nextStep).toBe(1);

    useStudioStore.getState().redo();
    expect(useStudioStore.getState().annotations).toHaveLength(2);
    expect(useStudioStore.getState().nextStep).toBe(2);

    useStudioStore.getState().commitHistorySnapshot();
    useStudioStore.getState().moveAnnotation("a1", 15, -5);
    expect(useStudioStore.getState().annotations[0].x).toBe(25);
    expect(useStudioStore.getState().annotations[0].y).toBe(5);

    useStudioStore.getState().undo();
    expect(useStudioStore.getState().annotations[0].x).toBe(10);
    expect(useStudioStore.getState().annotations[0].y).toBe(10);
  });

  it("unifies cropRect, updateAnnotation, clearAll, and selected color changes in undo/redo history", () => {
    const store = useStudioStore.getState();

    store.pushAnnotation({
      id: "r1",
      type: "rect",
      color: "#22d3ee",
      strokeWidth: 3,
      x: 20,
      y: 30,
      x2: 120,
      y2: 130,
    });
    store.setCropRect({ x: 10, y: 10, w: 300, h: 200 });
    expect(useStudioStore.getState().cropRect).toEqual({ x: 10, y: 10, w: 300, h: 200 });

    // Edit annotation text/coords with history recording
    store.updateAnnotation("r1", { x2: 180, y2: 190 }, true);
    expect(useStudioStore.getState().annotations[0].x2).toBe(180);

    // Changing color on selected item records snapshot
    useStudioStore.getState().setSelectedId("r1");
    useStudioStore.getState().setColor("#f43f5e");
    expect(useStudioStore.getState().annotations[0].color).toBe("#f43f5e");

    // clearAll wipes both annotations and cropRect, and is undoable
    useStudioStore.getState().clearAll();
    expect(useStudioStore.getState().annotations).toHaveLength(0);
    expect(useStudioStore.getState().cropRect).toBeNull();

    useStudioStore.getState().undo(); // restore before clearAll
    expect(useStudioStore.getState().annotations).toHaveLength(1);
    expect(useStudioStore.getState().annotations[0].color).toBe("#f43f5e");
    expect(useStudioStore.getState().cropRect).toEqual({ x: 10, y: 10, w: 300, h: 200 });

    useStudioStore.getState().undo(); // undo color change
    expect(useStudioStore.getState().annotations[0].color).toBe("#22d3ee");

    useStudioStore.getState().undo(); // undo resize
    expect(useStudioStore.getState().annotations[0].x2).toBe(120);

    useStudioStore.getState().undo(); // undo cropRect
    expect(useStudioStore.getState().cropRect).toBeNull();
  });

  it("resets beautify configuration when switching to a new capture", () => {
    useStudioStore.getState().updateBeautify({
      enabled: true,
      preset: "crimson-velvet",
      padding: 96,
      aspectRatio: "16:9",
      windowFrame: false,
    });
    expect(useStudioStore.getState().beautify.enabled).toBe(true);

    useStudioStore.getState().resetForNewCapture();
    const { beautify, annotations, cropRect, past, future, nextStep } =
      useStudioStore.getState();
    expect(beautify.enabled).toBe(false);
    expect(beautify.preset).toBe("obsidian-aurora");
    expect(beautify.padding).toBe(56);
    expect(beautify.aspectRatio).toBe("auto");
    expect(beautify.windowFrame).toBe(true);
    expect(annotations).toHaveLength(0);
    expect(cropRect).toBeNull();
    expect(past).toHaveLength(0);
    expect(future).toHaveLength(0);
    expect(nextStep).toBe(1);
  });

  it("tracks loadedCaptureId across tab switches and properly undoes strokeWidth changes", () => {
    const s = useStudioStore.getState();
    s.resetForNewCapture("cap-42");
    expect(useStudioStore.getState().loadedCaptureId).toBe("cap-42");

    s.pushAnnotation({
      id: "line-1",
      type: "arrow",
      color: "#d4455d",
      strokeWidth: 4,
      x: 0,
      y: 0,
      x2: 50,
      y2: 50,
    });
    useStudioStore.getState().setSelectedId("line-1");

    // Simulate LiquidSlider onStart snapshot BEFORE setStrokeWidth mutates annotations
    useStudioStore.getState().commitHistorySnapshot();
    useStudioStore.getState().setStrokeWidth(10);
    expect(useStudioStore.getState().annotations[0].strokeWidth).toBe(10);

    useStudioStore.getState().undo();
    expect(useStudioStore.getState().annotations[0].strokeWidth).toBe(4);
  });
});
