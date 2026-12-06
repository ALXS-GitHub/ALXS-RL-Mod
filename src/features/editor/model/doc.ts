import { z } from "zod";

/**
 * The editor's layer document. Stored as `doc` in the project JSON
 * (`src-tauri/src/editor/projects.rs` keeps it opaque, it is validated here).
 *
 * Coordinates are texture UV in [0, 1] (origin top-left, glTF convention):
 * `x`/`y` = layer centre, `w`/`h` = size as a fraction of the texture's
 * width/height, `rotation` in degrees (clockwise, in texture pixels).
 * Layers are ordered bottom → top.
 */

export const DOC_VERSION = 1;

/**
 * How a layer is coloured in game (hybrid decal convention):
 * - `team`: zone mask R — the player's primary colour (blue/orange per team)
 *   over the layer's luminance;
 * - `accent`: zone mask G — the player's accent colour;
 * - `fixed`: zone mask black — the layer's own colours.
 */
export const colorModes = ["team", "accent", "fixed"] as const;
export type ColorMode = (typeof colorModes)[number];

export const shapeKinds = ["rect", "ellipse", "stripe"] as const;
export type ShapeKind = (typeof shapeKinds)[number];

export const FONT_FAMILIES = [
  "Inter Variable",
  "Arial",
  "Arial Black",
  "Impact",
  "Segoe UI",
  "Georgia",
  "Times New Roman",
  "Courier New",
  "Trebuchet MS",
  "Comic Sans MS",
] as const;

const hex = z.string().regex(/^#[0-9a-f]{6}$/i);

export const transformSchema = z.object({
  x: z.number().finite(),
  y: z.number().finite(),
  w: z.number().finite().positive(),
  h: z.number().finite().positive(),
  rotation: z.number().finite().default(0),
  flipX: z.boolean().default(false),
  flipY: z.boolean().default(false),
});
export type Transform = z.infer<typeof transformSchema>;

const layerBase = {
  id: z.string().min(1),
  name: z.string(),
  visible: z.boolean().default(true),
  locked: z.boolean().default(false),
  opacity: z.number().min(0).max(1).default(1),
  mode: z.enum(colorModes).default("fixed"),
  /** Colour of shapes, text and fills in `fixed` mode. */
  color: hex.default("#ffffff"),
};

export const imageLayerSchema = z.object({
  ...layerBase,
  kind: z.literal("image"),
  /** File name inside the project's `assets/`. */
  asset: z.string().min(1),
  transform: transformSchema,
});

export const textLayerSchema = z.object({
  ...layerBase,
  kind: z.literal("text"),
  text: z.string(),
  font: z.string().min(1).default("Inter Variable"),
  weight: z.number().int().min(100).max(900).default(700),
  italic: z.boolean().default(false),
  transform: transformSchema,
});

export const shapeLayerSchema = z.object({
  ...layerBase,
  kind: z.literal("shape"),
  shape: z.enum(shapeKinds),
  /** Corner radius of rectangles, fraction of the shorter side (0..0.5). */
  radius: z.number().min(0).max(0.5).default(0),
  transform: transformSchema,
});

/** Fills the whole texture. */
export const fillLayerSchema = z.object({
  ...layerBase,
  kind: z.literal("fill"),
});

export const layerSchema = z.discriminatedUnion("kind", [
  imageLayerSchema,
  textLayerSchema,
  shapeLayerSchema,
  fillLayerSchema,
]);
export type ImageLayer = z.infer<typeof imageLayerSchema>;
export type TextLayer = z.infer<typeof textLayerSchema>;
export type ShapeLayer = z.infer<typeof shapeLayerSchema>;
export type FillLayer = z.infer<typeof fillLayerSchema>;
export type Layer = z.infer<typeof layerSchema>;
export type TransformedLayer = ImageLayer | TextLayer | ShapeLayer;

export const docKinds = ["decal", "ball"] as const;
export type DocKind = (typeof docKinds)[number];

export const baseCoatSchema = z.object({
  mode: z.enum(colorModes),
  color: hex,
});
export type BaseCoat = z.infer<typeof baseCoatSchema>;

export const editorDocSchema = z.object({
  version: z.literal(DOC_VERSION),
  kind: z.enum(docKinds),
  /** Car body (`BodyID`); `null` for the ball. */
  bodyId: z.number().int().nullable(),
  base: baseCoatSchema,
  layers: z.array(layerSchema),
  /** Last pack this project was saved as (prefills the dialogs). */
  pack: z
    .object({ name: z.string(), slot: z.string().nullable().default(null) })
    .nullable()
    .default(null),
});
export type EditorDoc = z.infer<typeof editorDocSchema>;

export function hasTransform(layer: Layer): layer is TransformedLayer {
  return layer.kind !== "fill";
}

/** Colour modes a document offers: the ball has no team zones. */
export function modesFor(kind: DocKind): readonly ColorMode[] {
  return kind === "ball" ? ["fixed"] : colorModes;
}

export function newDoc(kind: DocKind, bodyId: number | null): EditorDoc {
  return {
    version: DOC_VERSION,
    kind,
    bodyId: kind === "ball" ? null : bodyId,
    base: kind === "ball" ? { mode: "fixed", color: "#d9dde3" } : { mode: "team", color: "#ffffff" },
    layers: [],
    pack: null,
  };
}

export function newId(): string {
  return typeof crypto !== "undefined" && "randomUUID" in crypto
    ? crypto.randomUUID()
    : `${Date.now().toString(16)}-${Math.random().toString(16).slice(2, 14)}`;
}

const centred = (w: number, h: number): Transform => ({
  x: 0.5,
  y: 0.5,
  w,
  h,
  rotation: 0,
  flipX: false,
  flipY: false,
});

/**
 * Size of an image layer that keeps the image's pixel aspect on a texture of
 * `texW`×`texH`, `fraction` of the texture's larger side.
 */
export function fitImage(
  imgW: number,
  imgH: number,
  texW: number,
  texH: number,
  fraction = 0.3,
): { w: number; h: number } {
  const aspect = imgW / Math.max(1, imgH);
  const side = fraction * Math.max(texW, texH);
  const pxW = aspect >= 1 ? side : side * aspect;
  const pxH = aspect >= 1 ? side / aspect : side;
  return { w: pxW / texW, h: pxH / texH };
}

export function makeImageLayer(
  name: string,
  asset: string,
  size: { w: number; h: number },
  mode: ColorMode = "fixed",
): ImageLayer {
  return {
    id: newId(),
    name,
    kind: "image",
    asset,
    visible: true,
    locked: false,
    opacity: 1,
    mode,
    color: "#ffffff",
    transform: centred(size.w, size.h),
  };
}

export function makeTextLayer(name: string, text: string, mode: ColorMode, color: string): TextLayer {
  return {
    id: newId(),
    name,
    kind: "text",
    text,
    font: "Inter Variable",
    weight: 800,
    italic: false,
    visible: true,
    locked: false,
    opacity: 1,
    mode,
    color,
    transform: centred(0.3, 0.08),
  };
}

export function makeShapeLayer(name: string, shape: ShapeKind, mode: ColorMode, color: string): ShapeLayer {
  const size = shape === "stripe" ? { w: 1, h: 0.05 } : { w: 0.2, h: 0.2 };
  return {
    id: newId(),
    name,
    kind: "shape",
    shape,
    radius: 0,
    visible: true,
    locked: false,
    opacity: 1,
    mode,
    color,
    transform: centred(size.w, size.h),
  };
}

export function makeFillLayer(name: string, mode: ColorMode, color: string): FillLayer {
  return {
    id: newId(),
    name,
    kind: "fill",
    visible: true,
    locked: false,
    opacity: 1,
    mode,
    color,
  };
}

/** Copy with a new id, nudged so it does not hide the original. */
export function duplicateLayer(layer: Layer, name: string): Layer {
  if (!hasTransform(layer)) return { ...layer, id: newId(), name };
  const t = layer.transform;
  return {
    ...layer,
    id: newId(),
    name,
    transform: { ...t, x: t.x + 0.02, y: t.y + 0.02 },
  };
}

// ── Pure document edits ────────────────────────────────────────────────

export function updateLayer(doc: EditorDoc, id: string, patch: (layer: Layer) => Layer): EditorDoc {
  return { ...doc, layers: doc.layers.map((l) => (l.id === id ? patch(l) : l)) };
}

export function setTransform(doc: EditorDoc, id: string, transform: Transform): EditorDoc {
  return updateLayer(doc, id, (l) => (hasTransform(l) ? { ...l, transform } : l));
}

export function insertLayer(doc: EditorDoc, layer: Layer, aboveId?: string | null): EditorDoc {
  const at = aboveId ? doc.layers.findIndex((l) => l.id === aboveId) : -1;
  const layers = [...doc.layers];
  if (at >= 0) layers.splice(at + 1, 0, layer);
  else layers.push(layer);
  return { ...doc, layers };
}

export function removeLayer(doc: EditorDoc, id: string): EditorDoc {
  return { ...doc, layers: doc.layers.filter((l) => l.id !== id) };
}

/** Moves a layer by `delta` steps (positive = towards the top). */
export function moveLayer(doc: EditorDoc, id: string, delta: number): EditorDoc {
  const from = doc.layers.findIndex((l) => l.id === id);
  if (from < 0) return doc;
  const to = Math.max(0, Math.min(doc.layers.length - 1, from + delta));
  if (to === from) return doc;
  const layers = [...doc.layers];
  const [moved] = layers.splice(from, 1);
  if (moved) layers.splice(to, 0, moved);
  return { ...doc, layers };
}

/** Reorders the layers to match `ids` (top → bottom, as the panel lists them). */
export function reorderTopDown(doc: EditorDoc, ids: readonly string[]): EditorDoc {
  const byId = new Map(doc.layers.map((l) => [l.id, l]));
  const ordered = [...ids]
    .reverse()
    .map((id) => byId.get(id))
    .filter((l): l is Layer => Boolean(l));
  if (ordered.length !== doc.layers.length) return doc;
  return { ...doc, layers: ordered };
}

/** Image files a document references. */
export function referencedAssets(doc: EditorDoc): string[] {
  return [...new Set(doc.layers.flatMap((l) => (l.kind === "image" ? [l.asset] : [])))];
}

/** Parses a stored document; `null` when it is not one. */
export function parseDoc(raw: unknown): EditorDoc | null {
  const parsed = editorDocSchema.safeParse(raw);
  return parsed.success ? parsed.data : null;
}
