import type { EditorDoc, Layer, Transform } from "./doc";
import { hasTransform } from "./doc";

/**
 * Layer transforms, hit testing and UV maths. Pure: works in texture
 * pixels of a `W`×`H` texture so the same maths serve the preview (1024²),
 * the export (native size) and the 2D view (screen zoom on top).
 */

export interface Vec {
  x: number;
  y: number;
}

/** 2D affine matrix, canvas order: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`. */
export type Mat = readonly [number, number, number, number, number, number];

export const MIN_SIZE = 0.004;
export const MAX_SIZE = 4;

const rad = (deg: number) => (deg * Math.PI) / 180;
const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** Maps the layer's local unit square ([-0.5, 0.5]²) to texture pixels. */
export function layerMatrix(t: Transform, W: number, H: number): Mat {
  const r = rad(t.rotation);
  const cos = Math.cos(r);
  const sin = Math.sin(r);
  const sx = t.w * W * (t.flipX ? -1 : 1);
  const sy = t.h * H * (t.flipY ? -1 : 1);
  return [cos * sx, sin * sx, -sin * sy, cos * sy, t.x * W, t.y * H];
}

export function applyMat(m: Mat, p: Vec): Vec {
  return { x: m[0] * p.x + m[2] * p.y + m[4], y: m[1] * p.x + m[3] * p.y + m[5] };
}

export function invertMat(m: Mat): Mat | null {
  const [a, b, c, d, e, f] = m;
  const det = a * d - b * c;
  if (Math.abs(det) < 1e-12) return null;
  return [d / det, -b / det, -c / det, a / det, (c * f - d * e) / det, (b * e - a * f) / det];
}

/** Texture pixel → local unit coordinates of the layer. */
export function toLocal(t: Transform, W: number, H: number, p: Vec): Vec | null {
  const inv = invertMat(layerMatrix(t, W, H));
  return inv ? applyMat(inv, p) : null;
}

/** Whether a texture pixel falls inside the layer's box. */
export function containsPoint(t: Transform, W: number, H: number, p: Vec): boolean {
  const l = toLocal(t, W, H, p);
  return l !== null && Math.abs(l.x) <= 0.5 && Math.abs(l.y) <= 0.5;
}

/** Box corners in texture pixels: top-left, top-right, bottom-right, bottom-left (unflipped). */
export function corners(t: Transform, W: number, H: number): [Vec, Vec, Vec, Vec] {
  const m = layerMatrix({ ...t, flipX: false, flipY: false }, W, H);
  return [
    applyMat(m, { x: -0.5, y: -0.5 }),
    applyMat(m, { x: 0.5, y: -0.5 }),
    applyMat(m, { x: 0.5, y: 0.5 }),
    applyMat(m, { x: -0.5, y: 0.5 }),
  ];
}

export const handles = ["nw", "n", "ne", "e", "se", "s", "sw", "w", "rotate"] as const;
export type Handle = (typeof handles)[number];

/** Direction of each resize handle in the layer's local frame. */
const HANDLE_DIR: Record<Exclude<Handle, "rotate">, Vec> = {
  nw: { x: -1, y: -1 },
  n: { x: 0, y: -1 },
  ne: { x: 1, y: -1 },
  e: { x: 1, y: 0 },
  se: { x: 1, y: 1 },
  s: { x: 0, y: 1 },
  sw: { x: -1, y: 1 },
  w: { x: -1, y: 0 },
};

/** Handle positions in texture pixels; the rotate knob sits `rotateOffset` px above the top edge. */
export function handlePoints(t: Transform, W: number, H: number, rotateOffset: number): Record<Handle, Vec> {
  const r = rad(t.rotation);
  const hw = (t.w * W) / 2;
  const hh = (t.h * H) / 2;
  const c = { x: t.x * W, y: t.y * H };
  const place = (lx: number, ly: number): Vec => ({
    x: c.x + lx * Math.cos(r) - ly * Math.sin(r),
    y: c.y + lx * Math.sin(r) + ly * Math.cos(r),
  });
  const out = {} as Record<Handle, Vec>;
  for (const [h, d] of Object.entries(HANDLE_DIR) as [Exclude<Handle, "rotate">, Vec][]) {
    out[h] = place(d.x * hw, d.y * hh);
  }
  out.rotate = place(0, -hh - rotateOffset);
  return out;
}

/** The handle under `p` (texture pixels) within `radius` px, if any. */
export function handleAt(
  t: Transform,
  W: number,
  H: number,
  p: Vec,
  radius: number,
  rotateOffset: number,
): Handle | null {
  const pts = handlePoints(t, W, H, rotateOffset);
  let best: Handle | null = null;
  let bestD = radius;
  for (const h of handles) {
    const q = pts[h];
    const d = Math.hypot(q.x - p.x, q.y - p.y);
    if (d <= bestD) {
      best = h;
      bestD = d;
    }
  }
  return best;
}

export interface ResizeOptions {
  /** Keep the width/height ratio (corner handles). */
  keepAspect: boolean;
  /** Scale around the centre instead of the opposite edge. */
  fromCenter: boolean;
}

/** New transform when dragging resize handle `handle` to texture pixel `p`. */
export function resizeTransform(
  start: Transform,
  handle: Exclude<Handle, "rotate">,
  p: Vec,
  W: number,
  H: number,
  opts: ResizeOptions,
): Transform {
  const r = rad(start.rotation);
  const cos = Math.cos(r);
  const sin = Math.sin(r);
  const c = { x: start.x * W, y: start.y * H };
  // Pointer in the unrotated frame centred on the start centre.
  const dx = p.x - c.x;
  const dy = p.y - c.y;
  const lx = dx * cos + dy * sin;
  const ly = -dx * sin + dy * cos;
  const ow = start.w * W;
  const oh = start.h * H;
  const dir = HANDLE_DIR[handle];
  const minPx = 2;

  let nw = ow;
  let nh = oh;
  if (opts.fromCenter) {
    if (dir.x !== 0) nw = Math.max(minPx, 2 * Math.abs(lx));
    if (dir.y !== 0) nh = Math.max(minPx, 2 * Math.abs(ly));
  } else {
    const ax = (-dir.x * ow) / 2;
    const ay = (-dir.y * oh) / 2;
    if (dir.x !== 0) nw = Math.max(minPx, (lx - ax) * dir.x);
    if (dir.y !== 0) nh = Math.max(minPx, (ly - ay) * dir.y);
  }
  if (opts.keepAspect) {
    const s = dir.x !== 0 && dir.y !== 0 ? Math.max(nw / ow, nh / oh) : dir.x !== 0 ? nw / ow : nh / oh;
    nw = ow * s;
    nh = oh * s;
  }
  // The opposite edge/corner stays put (unless scaling from the centre).
  const cx = opts.fromCenter ? 0 : (dir.x * (nw - ow)) / 2;
  const cy = opts.fromCenter ? 0 : (dir.y * (nh - oh)) / 2;
  const ncx = c.x + cx * cos - cy * sin;
  const ncy = c.y + cx * sin + cy * cos;
  return {
    ...start,
    x: ncx / W,
    y: ncy / H,
    w: clamp(nw / W, MIN_SIZE, MAX_SIZE),
    h: clamp(nh / H, MIN_SIZE, MAX_SIZE),
  };
}

/** Angle in (-180, 180]. */
export function normalizeAngle(deg: number): number {
  const a = ((((deg + 180) % 360) + 360) % 360) - 180;
  return a === -180 ? 180 : a;
}

/** Rotation while dragging the rotate knob from `from` to `to` (texture pixels). */
export function rotateTransform(
  start: Transform,
  from: Vec,
  to: Vec,
  W: number,
  H: number,
  snapStep: number | null,
): Transform {
  const c = { x: start.x * W, y: start.y * H };
  const a0 = Math.atan2(from.y - c.y, from.x - c.x);
  const a1 = Math.atan2(to.y - c.y, to.x - c.x);
  let deg = start.rotation + ((a1 - a0) * 180) / Math.PI;
  if (snapStep) deg = Math.round(deg / snapStep) * snapStep;
  return { ...start, rotation: normalizeAngle(deg) };
}

/** Uniform scale around the centre (wheel, sliders). */
export function scaleTransform(t: Transform, factor: number): Transform {
  const f = Math.max(MIN_SIZE / Math.min(t.w, t.h), Math.min(MAX_SIZE / Math.max(t.w, t.h), factor));
  return { ...t, w: t.w * f, h: t.h * f };
}

export interface SnapResult {
  x: number;
  y: number;
  /** Guides to draw (UV), when snapped. */
  guideX: number | null;
  guideY: number | null;
}

/**
 * Snaps a layer centre (UV) to the closest target within `threshold` UV
 * (per axis). Targets: the texture centre and other layers' centres.
 */
export function snapCenter(
  x: number,
  y: number,
  targetsX: readonly number[],
  targetsY: readonly number[],
  thresholdX: number,
  thresholdY: number,
): SnapResult {
  const pick = (v: number, targets: readonly number[], th: number) => {
    let best: number | null = null;
    let bestD = th;
    for (const t of targets) {
      const d = Math.abs(t - v);
      if (d <= bestD) {
        best = t;
        bestD = d;
      }
    }
    return best;
  };
  const sx = pick(x, targetsX, thresholdX);
  const sy = pick(y, targetsY, thresholdY);
  return { x: sx ?? x, y: sy ?? y, guideX: sx, guideY: sy };
}

/** Snap targets of a document: the centre and every other visible layer's centre. */
export function snapTargets(doc: EditorDoc, exceptId: string): { xs: number[]; ys: number[] } {
  const xs = [0.5];
  const ys = [0.5];
  for (const l of doc.layers) {
    if (l.id === exceptId || !l.visible || !hasTransform(l)) continue;
    xs.push(l.transform.x);
    ys.push(l.transform.y);
  }
  return { xs, ys };
}

/** Shortest signed difference of two U coordinates on a texture that wraps horizontally. */
export function wrapDelta(d: number): number {
  return ((((d + 0.5) % 1) + 1) % 1) - 0.5;
}

/** U back into [0, 1). */
export function wrapUnit(u: number): number {
  return ((u % 1) + 1) % 1;
}

/** Horizontal copies to test or draw: the ball's texture wraps around the sphere. */
export function wrapOffsets(wraps: boolean): readonly number[] {
  return wraps ? [0, -1, 1] : [0];
}

/** Topmost visible, unlocked layer with a box under `uv`. */
export function layerAt(doc: EditorDoc, uv: Vec, W: number, H: number, wraps: boolean): Layer | null {
  for (let i = doc.layers.length - 1; i >= 0; i--) {
    const l = doc.layers[i];
    if (!l?.visible || l.locked || !hasTransform(l)) continue;
    for (const off of wrapOffsets(wraps)) {
      if (containsPoint(l.transform, W, H, { x: (uv.x + off) * W, y: uv.y * H })) return l;
    }
  }
  return null;
}

/** UV of a layer moved by a UV delta; on a wrapping texture the centre stays in [0, 1). */
export function moveBy(t: Transform, du: number, dv: number, wraps: boolean): Transform {
  const x = t.x + du;
  return { ...t, x: wraps ? wrapUnit(x) : x, y: t.y + dv };
}
