import { describe, it, expect } from "vitest";
import {
  computeRenderLayout,
  getAnnotationBounds,
  getAnnotationHandles,
  hitTestAnnotation,
  hitTestHandle,
  pointToSegmentDistance,
} from "./canvasRenderer";
import {
  nextColorFormat,
  rgbToHex,
  rgbToHsl,
  rgbToOklch,
} from "../../lib/color-utils";
import type { AnnotationItem, BeautifyConfig } from "../../stores/useStudioStore";

const BASE_BEAUTIFY: BeautifyConfig = {
  enabled: false,
  preset: "obsidian-aurora",
  padding: 56,
  borderRadius: 16,
  shadow: 65,
  windowFrame: true,
  aspectRatio: "auto",
};

describe("canvasRenderer geometry and hit-testing", () => {
  it("computes layout with crop clamping, beautify padding, chrome height, and aspect ratios", () => {
    const raw = computeRenderLayout(1920, 1080, BASE_BEAUTIFY, null);
    expect(raw).toEqual({
      canvasW: 1920,
      canvasH: 1080,
      imgX: 0,
      imgY: 0,
      imgW: 1920,
      imgH: 1080,
      chromeH: 0,
      srcX: 0,
      srcY: 0,
      srcW: 1920,
      srcH: 1080,
    });

    const cropped = computeRenderLayout(
      800,
      600,
      { ...BASE_BEAUTIFY, enabled: true, padding: 40, windowFrame: true, aspectRatio: "16:9" },
      { x: 100, y: 50, w: 400, h: 300 }
    );
    expect(cropped.srcX).toBe(100);
    expect(cropped.srcY).toBe(50);
    expect(cropped.srcW).toBe(400);
    expect(cropped.srcH).toBe(300);
    expect(cropped.chromeH).toBe(34);
    expect(Math.abs(cropped.canvasW / cropped.canvasH - 16 / 9)).toBeLessThan(0.02);
    expect(cropped.imgX).toBeGreaterThanOrEqual(40);
    expect(cropped.imgY).toBeGreaterThanOrEqual(40 + 34);
  });

  it("hit-tests diagonal arrows by segment distance rather than bounding box", () => {
    const arrow: AnnotationItem = {
      id: "arr-1",
      type: "arrow",
      color: "#22d3ee",
      strokeWidth: 4,
      x: 0,
      y: 0,
      x2: 200,
      y2: 200,
    };

    expect(pointToSegmentDistance(100, 100, 0, 0, 200, 200)).toBeCloseTo(0, 5);
    // Point on diagonal hits
    expect(hitTestAnnotation([arrow], 100, 104)?.id).toBe("arr-1");
    // Point inside bounding box (0..200, 0..200) but far from diagonal misses
    expect(hitTestAnnotation([arrow], 180, 20)).toBeNull();
  });

  it("hit-tests pen polylines, step badges, multiline text, and respects top Z-order", () => {
    const pen: AnnotationItem = {
      id: "pen-1",
      type: "pen",
      color: "#fbbf24",
      strokeWidth: 4,
      x: 10,
      y: 10,
      x2: 110,
      y2: 60,
      points: [
        { x: 10, y: 10 },
        { x: 60, y: 10 },
        { x: 110, y: 60 },
      ],
    };
    const text: AnnotationItem = {
      id: "txt-1",
      type: "text",
      color: "#ffffff",
      strokeWidth: 4,
      x: 300,
      y: 200,
      x2: 300,
      y2: 200,
      text: "Line one\nSecond longer line",
    };
    const step: AnnotationItem = {
      id: "step-1",
      type: "step",
      color: "#22d3ee",
      strokeWidth: 4,
      x: 60,
      y: 10,
      x2: 60,
      y2: 10,
      stepNumber: 1,
    };

    const txtBounds = getAnnotationBounds(text);
    expect(txtBounds.h).toBeGreaterThan(55);
    expect(hitTestAnnotation([pen, text, step], 320, 230)?.id).toBe("txt-1");
    // Overlap at (60, 10): top-most item (step) wins over pen
    expect(hitTestAnnotation([pen, text, step], 60, 10)?.id).toBe("step-1");
    // Point only along pen segment hits pen
    expect(hitTestAnnotation([pen, text, step], 105, 55)?.id).toBe("pen-1");
  });

  it("returns and hit-tests resize handles for arrows and rectangular tools", () => {
    const arrow: AnnotationItem = {
      id: "a1",
      type: "arrow",
      color: "#fff",
      strokeWidth: 4,
      x: 20,
      y: 40,
      x2: 180,
      y2: 90,
    };
    expect(getAnnotationHandles(arrow).map((h) => h.handle)).toEqual(["start", "end"]);
    expect(hitTestHandle(arrow, 22, 38)).toBe("start");
    expect(hitTestHandle(arrow, 178, 92)).toBe("end");
    expect(hitTestHandle(arrow, 100, 65)).toBeNull();

    const blur: AnnotationItem = {
      id: "b1",
      type: "blur",
      color: "#fff",
      strokeWidth: 6,
      x: 200,
      y: 150,
      x2: 100,
      y2: 50, // intentionally inverted drag
    };
    expect(getAnnotationHandles(blur)).toEqual([
      { handle: "nw", x: 100, y: 50 },
      { handle: "ne", x: 200, y: 50 },
      { handle: "se", x: 200, y: 150 },
      { handle: "sw", x: 100, y: 150 },
    ]);
    expect(hitTestHandle(blur, 102, 48)).toBe("nw");
    expect(hitTestHandle(blur, 198, 152)).toBe("se");
  });
});

describe("color-utils (HEX / RGB / HSL / OKLCH)", () => {
  it("formats HEX, HSL, and CSS Color 4 OKLCH accurately", () => {
    expect(rgbToHex(34, 211, 238)).toBe("#22D3EE");
    expect(rgbToHex(-10, 300, 128)).toBe("#00FF80");

    expect(rgbToHsl(255, 0, 0)).toBe("hsl(0, 100%, 50%)");
    expect(rgbToHsl(0, 255, 0)).toBe("hsl(120, 100%, 50%)");
    expect(rgbToHsl(0, 0, 255)).toBe("hsl(240, 100%, 50%)");

    // Standard OKLCH reference values for sRGB black, white, and primary red (#FF0000)
    expect(rgbToOklch(0, 0, 0)).toBe("oklch(0.0% 0.000 0)");
    expect(rgbToOklch(255, 255, 255)).toBe("oklch(100.0% 0.000 0)");
    expect(rgbToOklch(255, 0, 0)).toBe("oklch(62.8% 0.258 29.2)");
  });

  it("cycles through all four color formats cleanly", () => {
    expect(nextColorFormat("HEX")).toBe("RGB");
    expect(nextColorFormat("RGB")).toBe("HSL");
    expect(nextColorFormat("HSL")).toBe("OKLCH");
    expect(nextColorFormat("OKLCH")).toBe("HEX");
  });
});
