import { describe, expect, it } from "vitest";
import { makeShapeLayer, newDoc, type Transform } from "./doc";
import {
  applyMat,
  containsPoint,
  corners,
  handleAt,
  invertMat,
  layerAt,
  layerMatrix,
  moveBy,
  normalizeAngle,
  resizeTransform,
  rotateTransform,
  scaleTransform,
  snapCenter,
  toLocal,
  wrapDelta,
  wrapUnit,
} from "./geometry";

const T = (p: Partial<Transform> = {}): Transform => ({
  x: 0.5,
  y: 0.5,
  w: 0.2,
  h: 0.1,
  rotation: 0,
  flipX: false,
  flipY: false,
  ...p,
});

const close = (a: number, b: number, eps = 1e-6) => expect(Math.abs(a - b)).toBeLessThan(eps);

describe("layer matrix", () => {
  it("maps the local square to texture pixels", () => {
    const m = layerMatrix(T(), 1000, 1000);
    const c = applyMat(m, { x: 0, y: 0 });
    expect(c).toEqual({ x: 500, y: 500 });
    const br = applyMat(m, { x: 0.5, y: 0.5 });
    close(br.x, 600);
    close(br.y, 550);
  });

  it("rotates clockwise in texture space and inverts", () => {
    const m = layerMatrix(T({ rotation: 90 }), 1000, 1000);
    const right = applyMat(m, { x: 0.5, y: 0 });
    close(right.x, 500);
    close(right.y, 600);
    const inv = invertMat(m);
    expect(inv).not.toBeNull();
    if (!inv) return;
    const back = applyMat(inv, right);
    close(back.x, 0.5);
    close(back.y, 0);
  });

  it("flips mirror the local axes but not the box", () => {
    const l = toLocal(T({ flipX: true }), 1000, 1000, { x: 590, y: 500 });
    expect(l?.x).toBeLessThan(0);
    const box = corners(T({ flipX: true }), 1000, 1000);
    close(box[0].x, 400);
  });

  it("hit tests rotated boxes", () => {
    const t = T({ rotation: 45, w: 0.2, h: 0.02 });
    expect(containsPoint(t, 1000, 1000, { x: 560, y: 560 })).toBe(true);
    expect(containsPoint(t, 1000, 1000, { x: 560, y: 440 })).toBe(false);
  });
});

describe("handles", () => {
  it("finds the handle under the pointer", () => {
    const t = T();
    expect(handleAt(t, 1000, 1000, { x: 601, y: 551 }, 5, 20)).toBe("se");
    expect(handleAt(t, 1000, 1000, { x: 500, y: 430 }, 5, 20)).toBe("rotate");
    expect(handleAt(t, 1000, 1000, { x: 500, y: 500 }, 5, 20)).toBeNull();
  });

  it("resizes from the opposite corner, keeping the aspect", () => {
    const next = resizeTransform(T(), "se", { x: 700, y: 560 }, 1000, 1000, {
      keepAspect: true,
      fromCenter: false,
    });
    // Width doubles (100 → 300 px from the fixed corner at 400,450).
    close(next.w, 0.3);
    close(next.h, 0.15);
    const tl = corners(next, 1000, 1000)[0];
    close(tl.x, 400);
    close(tl.y, 450);
  });

  it("resizes one side freely, or from the centre", () => {
    const side = resizeTransform(T(), "e", { x: 650, y: 999 }, 1000, 1000, {
      keepAspect: false,
      fromCenter: false,
    });
    close(side.w, 0.25);
    close(side.h, 0.1);
    close(side.x, 0.525);
    const centre = resizeTransform(T(), "e", { x: 650, y: 500 }, 1000, 1000, {
      keepAspect: false,
      fromCenter: true,
    });
    close(centre.w, 0.3);
    close(centre.x, 0.5);
  });

  it("resizes in the layer's rotated frame", () => {
    const t = T({ rotation: 90 });
    // The layer's "e" edge points down once rotated by 90°.
    const next = resizeTransform(t, "e", { x: 500, y: 700 }, 1000, 1000, {
      keepAspect: false,
      fromCenter: false,
    });
    close(next.w, 0.3);
    close(next.x, 0.5);
    close(next.y, 0.55);
  });

  it("never collapses a layer", () => {
    const next = resizeTransform(T(), "se", { x: 0, y: 0 }, 1000, 1000, {
      keepAspect: false,
      fromCenter: false,
    });
    expect(next.w).toBeGreaterThan(0);
    expect(next.h).toBeGreaterThan(0);
  });

  it("rotates around the centre, with optional snapping", () => {
    const r = rotateTransform(T(), { x: 600, y: 500 }, { x: 500, y: 600 }, 1000, 1000, null);
    close(r.rotation, 90);
    const s = rotateTransform(T(), { x: 600, y: 500 }, { x: 600, y: 520 }, 1000, 1000, 15);
    close(s.rotation, 15);
    expect(normalizeAngle(190)).toBe(-170);
    expect(normalizeAngle(-180)).toBe(180);
  });

  it("scales uniformly within limits", () => {
    const s = scaleTransform(T(), 2);
    close(s.w, 0.4);
    close(s.h, 0.2);
    expect(scaleTransform(T(), 1e9).w).toBeLessThanOrEqual(4);
  });
});

describe("snapping and UV", () => {
  it("snaps to the closest target per axis", () => {
    const s = snapCenter(0.503, 0.3, [0.5, 0.51], [0.5], 0.01, 0.01);
    expect(s.x).toBe(0.5);
    expect(s.guideX).toBe(0.5);
    expect(s.y).toBe(0.3);
    expect(s.guideY).toBeNull();
  });

  it("wraps U on the ball", () => {
    close(wrapDelta(0.95 - 0.05), -0.1);
    close(wrapDelta(0.1), 0.1);
    close(wrapUnit(-0.25), 0.75);
    close(moveBy(T({ x: 0.95 }), 0.1, 0, true).x, 0.05);
    close(moveBy(T({ x: 0.95 }), 0.1, 0, false).x, 1.05);
  });

  it("picks the topmost unlocked visible layer, across the seam when wrapping", () => {
    const below = makeShapeLayer("a", "rect", "fixed", "#ffffff");
    const above = { ...makeShapeLayer("b", "rect", "fixed", "#ffffff"), locked: true };
    const top = makeShapeLayer("c", "ellipse", "fixed", "#ffffff");
    top.transform = T({ x: 0.98, w: 0.1 });
    const doc = { ...newDoc("ball", null), layers: [below, above, top] };
    expect(layerAt(doc, { x: 0.5, y: 0.5 }, 1000, 1000, false)?.id).toBe(below.id);
    expect(layerAt(doc, { x: 0.01, y: 0.5 }, 1000, 1000, true)?.id).toBe(top.id);
    expect(layerAt(doc, { x: 0.01, y: 0.5 }, 1000, 1000, false)).toBeNull();
  });
});
