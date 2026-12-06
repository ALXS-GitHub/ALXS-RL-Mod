import type { ColorMode, EditorDoc, Layer, TextLayer, TransformedLayer } from "../model/doc";
import { hasTransform } from "../model/doc";
import { corners, wrapOffsets } from "../model/geometry";
import { artColor, ZONE_COLOR } from "../model/zones";
import type { AssetStore } from "./assets";

/**
 * Draws a layer document onto a canvas, in one of three passes:
 * - `art`: `1_Diffuse_Skin` — literal colours, painted zones in white/shading;
 * - `zones`: `2_Diffuse_Skin_Mask` — R team, G accent, black = art;
 * - `preview`: what the game shows with the given colours (2D view,
 *   thumbnails). The 3D view combines `art` + `zones` in a shader instead.
 * Same function for the live preview (small canvas) and the export
 * (native size): coordinates are UV.
 */

export type ComposePass = "art" | "zones" | "preview";

export interface Palette {
  team: string;
  accent: string;
}

export interface ComposeOptions {
  pass: ComposePass;
  /** Preview colours (`preview` pass). */
  palette: Palette;
  /** The texture wraps horizontally (ball). */
  wraps: boolean;
}

/** Font shorthand of a text layer at `px` pixels. */
export function fontSpec(layer: Pick<TextLayer, "font" | "weight" | "italic">, px: number): string {
  return `${layer.italic ? "italic " : ""}${layer.weight} ${Math.max(1, Math.round(px))}px "${layer.font}"`;
}

let measureCtx: CanvasRenderingContext2D | null = null;

/** Width / font size of a text at its font (1 = as wide as the font size). */
export function textAspect(layer: Pick<TextLayer, "font" | "weight" | "italic" | "text">): number {
  measureCtx ??= document.createElement("canvas").getContext("2d");
  if (!measureCtx) return Math.max(1, layer.text.length) * 0.6;
  measureCtx.font = fontSpec(layer, 100);
  return Math.max(0.2, measureCtx.measureText(layer.text || " ").width / 100);
}

function flatColor(mode: ColorMode, color: string, opts: ComposeOptions): string {
  switch (opts.pass) {
    case "art":
      return artColor(mode, color);
    case "zones":
      return ZONE_COLOR[mode];
    case "preview":
      return mode === "team" ? opts.palette.team : mode === "accent" ? opts.palette.accent : color;
  }
}

/** What an image layer draws in a pass. */
function imageSource(
  layer: Extract<Layer, { kind: "image" }>,
  assets: AssetStore,
  opts: ComposeOptions,
): CanvasImageSource | null {
  if (opts.pass === "zones") return assets.tint(layer.asset, "silhouette", ZONE_COLOR[layer.mode]);
  if (opts.pass === "preview" && layer.mode !== "fixed") {
    return assets.tint(layer.asset, "shade", layer.mode === "team" ? opts.palette.team : opts.palette.accent);
  }
  return assets.image(layer.asset);
}

function drawTransformed(
  ctx: CanvasRenderingContext2D,
  layer: TransformedLayer,
  W: number,
  H: number,
  assets: AssetStore,
  opts: ComposeOptions,
) {
  const t = layer.transform;
  const pw = t.w * W;
  const ph = t.h * H;
  const fill = flatColor(layer.mode, layer.color, opts);
  let image: CanvasImageSource | null = null;
  if (layer.kind === "image") {
    image = imageSource(layer, assets, opts);
    if (!image) return;
  }
  if (layer.kind === "text") assets.font(fontSpec(layer, 64));

  for (const off of wrapOffsets(opts.wraps)) {
    ctx.save();
    ctx.translate((t.x + off) * W, t.y * H);
    ctx.rotate((t.rotation * Math.PI) / 180);
    ctx.scale(t.flipX ? -1 : 1, t.flipY ? -1 : 1);
    ctx.fillStyle = fill;
    switch (layer.kind) {
      case "image":
        if (image) ctx.drawImage(image, -pw / 2, -ph / 2, pw, ph);
        break;
      case "shape": {
        ctx.beginPath();
        if (layer.shape === "ellipse") {
          ctx.ellipse(0, 0, pw / 2, ph / 2, 0, 0, Math.PI * 2);
        } else {
          const r = layer.shape === "rect" ? layer.radius * Math.min(pw, ph) : 0;
          ctx.roundRect(-pw / 2, -ph / 2, pw, ph, r);
        }
        ctx.fill();
        break;
      }
      case "text": {
        // The box height is the font size; the text is stretched to the box width.
        ctx.font = fontSpec(layer, ph);
        ctx.textAlign = "center";
        ctx.textBaseline = "alphabetic";
        const m = ctx.measureText(layer.text || " ");
        const mid = (m.actualBoundingBoxAscent - m.actualBoundingBoxDescent) / 2;
        ctx.scale(pw / Math.max(1, m.width), 1);
        ctx.fillText(layer.text, 0, mid);
        break;
      }
    }
    ctx.restore();
  }
}

/** Draws `doc` on `ctx` (a `W`×`H` canvas, identity transform). */
export function composeDoc(
  ctx: CanvasRenderingContext2D,
  doc: EditorDoc,
  W: number,
  H: number,
  assets: AssetStore,
  opts: ComposeOptions,
) {
  ctx.save();
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.globalAlpha = 1;
  ctx.globalCompositeOperation = "source-over";
  ctx.imageSmoothingQuality = "high";
  ctx.fillStyle = flatColor(doc.base.mode, doc.base.color, opts);
  ctx.fillRect(0, 0, W, H);
  for (const layer of doc.layers) {
    if (!layer.visible || layer.opacity <= 0) continue;
    ctx.globalAlpha = layer.opacity;
    if (hasTransform(layer)) {
      drawTransformed(ctx, layer, W, H, assets, opts);
    } else {
      ctx.fillStyle = flatColor(layer.mode, layer.color, opts);
      ctx.fillRect(0, 0, W, H);
    }
  }
  ctx.restore();
}

/** Selection outline drawn over the 3D body (transparent canvas). */
export function drawSelection(
  ctx: CanvasRenderingContext2D,
  layer: Layer | null,
  W: number,
  H: number,
  wraps: boolean,
  color: string,
) {
  ctx.clearRect(0, 0, W, H);
  if (!layer || !hasTransform(layer) || !layer.visible) return;
  ctx.save();
  ctx.strokeStyle = color;
  ctx.fillStyle = color;
  ctx.lineWidth = Math.max(2, W / 340);
  ctx.setLineDash([ctx.lineWidth * 4, ctx.lineWidth * 3]);
  for (const off of wrapOffsets(wraps)) {
    const pts = corners({ ...layer.transform, x: layer.transform.x + off }, W, H);
    ctx.beginPath();
    for (const [i, p] of pts.entries()) {
      if (i === 0) ctx.moveTo(p.x, p.y);
      else ctx.lineTo(p.x, p.y);
    }
    ctx.closePath();
    ctx.globalAlpha = 0.08;
    ctx.fill();
    ctx.globalAlpha = 0.95;
    ctx.stroke();
  }
  ctx.restore();
}

/** A canvas of the given size (2D context guaranteed). */
export function makeCanvas(
  w: number,
  h: number,
): { canvas: HTMLCanvasElement; ctx: CanvasRenderingContext2D } {
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(w));
  canvas.height = Math.max(1, Math.round(h));
  const ctx = canvas.getContext("2d", { willReadFrequently: false });
  if (!ctx) throw new Error("2D canvas unavailable");
  return { canvas, ctx };
}

/** PNG bytes of a canvas. */
export async function canvasPng(canvas: HTMLCanvasElement): Promise<Uint8Array> {
  const blob = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, "image/png"));
  if (!blob) throw new Error("PNG encoding failed");
  return new Uint8Array(await blob.arrayBuffer());
}

/** Size of the live preview textures: the native size capped at `max`. */
export function previewSize(w: number, h: number, max = 1024): { w: number; h: number } {
  const s = Math.min(1, max / Math.max(w, h));
  return { w: Math.max(1, Math.round(w * s)), h: Math.max(1, Math.round(h * s)) };
}

/** Draws the triangles of a UV set (body mesh) as a guide. */
export function drawUvWireframe(
  ctx: CanvasRenderingContext2D,
  uv: ArrayLike<number>,
  index: ArrayLike<number> | null,
  W: number,
  H: number,
) {
  const count = index ? index.length : uv.length / 2;
  ctx.beginPath();
  const at = (i: number) => (index ? (index[i] ?? 0) : i);
  for (let i = 0; i + 2 < count; i += 3) {
    const a = at(i);
    const b = at(i + 1);
    const c = at(i + 2);
    ctx.moveTo((uv[a * 2] ?? 0) * W, (uv[a * 2 + 1] ?? 0) * H);
    ctx.lineTo((uv[b * 2] ?? 0) * W, (uv[b * 2 + 1] ?? 0) * H);
    ctx.lineTo((uv[c * 2] ?? 0) * W, (uv[c * 2 + 1] ?? 0) * H);
    ctx.closePath();
  }
  ctx.stroke();
}
