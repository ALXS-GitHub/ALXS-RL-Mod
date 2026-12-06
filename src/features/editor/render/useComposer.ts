import { useEffect, useMemo, useState } from "react";
import type { EditorDoc } from "../model/doc";
import type { AssetStore } from "./assets";
import { canvasPng, composeDoc, drawSelection, makeCanvas, type Palette, previewSize } from "./compose";
import type { SceneTextures } from "./scene";

export interface LiveCanvases {
  /** Preview size (the native size capped at 1024). */
  w: number;
  h: number;
  art: HTMLCanvasElement;
  zones: HTMLCanvasElement | null;
  preview: HTMLCanvasElement;
  overlay: HTMLCanvasElement;
  /** Same canvases, as the 3D scene takes them. */
  scene: SceneTextures;
}

/**
 * Live textures of the editor, recomposed when the document, the preview
 * colours, the selection or a loaded image change. `version` bumps after
 * each pass so the 3D and 2D views redraw.
 */
export function useComposer(
  doc: EditorDoc,
  skin: { width: number; height: number },
  assets: AssetStore,
  palette: Palette,
  selectedId: string | null,
  selectionColor: string,
): { canvases: LiveCanvases; version: number } {
  const wraps = doc.kind === "ball";
  const withZones = doc.kind === "decal";
  const canvases = useMemo<LiveCanvases>(() => {
    const { w, h } = previewSize(skin.width, skin.height);
    const art = makeCanvas(w, h).canvas;
    const zones = withZones ? makeCanvas(w, h).canvas : null;
    const preview = makeCanvas(w, h).canvas;
    const overlay = makeCanvas(w, h).canvas;
    return { w, h, art, zones, preview, overlay, scene: { art, zones, overlay } };
  }, [skin.width, skin.height, withZones]);

  const [loaded, setLoaded] = useState(0);
  useEffect(() => assets.subscribe(() => setLoaded((n) => n + 1)), [assets]);

  const [version, setVersion] = useState(0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `loaded` signals new images/fonts
  useEffect(() => {
    const { w, h } = canvases;
    const ctx = (c: HTMLCanvasElement) => c.getContext("2d");
    const base = { palette, wraps };
    const art = ctx(canvases.art);
    if (art) composeDoc(art, doc, w, h, assets, { ...base, pass: "art" });
    const zones = canvases.zones ? ctx(canvases.zones) : null;
    if (zones) composeDoc(zones, doc, w, h, assets, { ...base, pass: "zones" });
    const preview = ctx(canvases.preview);
    if (preview) composeDoc(preview, doc, w, h, assets, { ...base, pass: "preview" });
    const overlay = ctx(canvases.overlay);
    if (overlay) {
      const sel = doc.layers.find((l) => l.id === selectedId) ?? null;
      drawSelection(overlay, sel, w, h, wraps, selectionColor);
    }
    setVersion((v) => v + 1);
  }, [doc, canvases, assets, palette, selectedId, selectionColor, wraps, loaded]);

  return { canvases, version };
}

export interface FullRender {
  /** `art` + `zones` (car) or `ball` (ball). */
  textures: { role: "art" | "zones" | "ball"; png: Uint8Array }[];
  thumb: Uint8Array;
}

/** Native-size textures of a document (export), plus a small preview. */
export async function renderFull(
  doc: EditorDoc,
  skin: { width: number; height: number },
  assets: AssetStore,
  palette: Palette,
): Promise<FullRender> {
  await assets.ready(doc);
  const wraps = doc.kind === "ball";
  const W = skin.width;
  const H = skin.height;
  const textures: FullRender["textures"] = [];
  const passes: ["art" | "zones" | "ball", "art" | "zones"][] =
    doc.kind === "ball"
      ? [["ball", "art"]]
      : [
          ["art", "art"],
          ["zones", "zones"],
        ];
  for (const [role, pass] of passes) {
    const { canvas, ctx } = makeCanvas(W, H);
    composeDoc(ctx, doc, W, H, assets, { pass, palette, wraps });
    textures.push({ role, png: await canvasPng(canvas) });
  }
  return { textures, thumb: await renderThumb(doc, skin, assets, palette) };
}

/** 256 px preview of the result (projects list). */
export async function renderThumb(
  doc: EditorDoc,
  skin: { width: number; height: number },
  assets: AssetStore,
  palette: Palette,
): Promise<Uint8Array> {
  const { w, h } = previewSize(skin.width, skin.height, 256);
  const { canvas, ctx } = makeCanvas(w, h);
  composeDoc(ctx, doc, w, h, assets, { pass: "preview", palette, wraps: doc.kind === "ball" });
  return canvasPng(canvas);
}
