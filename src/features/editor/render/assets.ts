import { convertFileSrc } from "@tauri-apps/api/core";
import type { ProjectAsset } from "../api";
import type { EditorDoc } from "../model/doc";

/** Longest side of the cached tinted copies of an image. */
const TINT_MAX = 2048;

type Tint = "silhouette" | "shade";

/**
 * Images of a project (decoded once) and their tinted copies, plus the
 * fonts text layers use. Assets load from the app data folder through the
 * asset protocol (CORS-enabled, so canvases stay readable for export).
 */
export class AssetStore {
  private paths = new Map<string, string>();
  private images = new Map<string, HTMLImageElement>();
  private loading = new Map<string, Promise<HTMLImageElement | null>>();
  private tinted = new Map<string, HTMLCanvasElement>();
  private fonts = new Set<string>();
  private listeners = new Set<() => void>();

  /** Called when an image or a font finished loading (re-compose). */
  subscribe(fn: () => void): () => void {
    this.listeners.add(fn);
    return () => this.listeners.delete(fn);
  }

  private emit() {
    for (const fn of this.listeners) fn();
  }

  reset(assets: readonly ProjectAsset[]) {
    this.paths.clear();
    this.images.clear();
    this.loading.clear();
    this.tinted.clear();
    for (const a of assets) this.paths.set(a.fileName, a.path);
  }

  add(asset: ProjectAsset) {
    this.paths.set(asset.fileName, asset.path);
  }

  /** The decoded image, or `null` while it loads (loading starts here). */
  image(fileName: string): HTMLImageElement | null {
    const img = this.images.get(fileName);
    if (img) return img;
    void this.load(fileName);
    return null;
  }

  load(fileName: string): Promise<HTMLImageElement | null> {
    const done = this.images.get(fileName);
    if (done) return Promise.resolve(done);
    const pending = this.loading.get(fileName);
    if (pending) return pending;
    const path = this.paths.get(fileName);
    if (!path) return Promise.resolve(null);
    const promise = new Promise<HTMLImageElement | null>((resolve) => {
      const img = new Image();
      img.crossOrigin = "anonymous";
      img.decoding = "async";
      img.onload = () => {
        this.images.set(fileName, img);
        this.loading.delete(fileName);
        this.emit();
        resolve(img);
      };
      img.onerror = () => {
        this.loading.delete(fileName);
        console.warn(`[editor] image ${fileName} could not be loaded`);
        resolve(null);
      };
      img.src = convertFileSrc(path);
    });
    this.loading.set(fileName, promise);
    return promise;
  }

  /**
   * Tinted copy of an image: `silhouette` = its shape filled with `color`
   * (zone mask); `shade` = its luminance × `color` (painted zone preview).
   */
  tint(fileName: string, mode: Tint, color: string): HTMLCanvasElement | null {
    const key = `${fileName}|${mode}|${color}`;
    const cached = this.tinted.get(key);
    if (cached) return cached;
    const img = this.image(fileName);
    if (!img) return null;
    const scale = Math.min(1, TINT_MAX / Math.max(img.naturalWidth, img.naturalHeight, 1));
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(img.naturalWidth * scale));
    canvas.height = Math.max(1, Math.round(img.naturalHeight * scale));
    const ctx = canvas.getContext("2d");
    if (!ctx) return null;
    if (mode === "shade") ctx.filter = "grayscale(1)";
    ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
    ctx.filter = "none";
    ctx.globalCompositeOperation = mode === "shade" ? "multiply" : "source-in";
    ctx.fillStyle = color;
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    if (mode === "shade") {
      // Multiply filled the transparent areas too: restore the image's alpha.
      ctx.globalCompositeOperation = "destination-in";
      ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
    }
    // Keep the cache small: tints follow the preview colours.
    if (this.tinted.size > 64) this.tinted.clear();
    this.tinted.set(key, canvas);
    return canvas;
  }

  /** Makes sure a font is available to canvases (re-composes once loaded). */
  font(spec: string) {
    if (this.fonts.has(spec) || typeof document === "undefined" || !document.fonts) return;
    this.fonts.add(spec);
    if (document.fonts.check(spec)) return;
    void document.fonts
      .load(spec)
      .then(() => this.emit())
      .catch(() => undefined);
  }

  /** Waits for every image the document uses (before a full-size export). */
  async ready(doc: EditorDoc): Promise<void> {
    const files = [...new Set(doc.layers.flatMap((l) => (l.kind === "image" ? [l.asset] : [])))];
    await Promise.all(files.map((f) => this.load(f)));
    if (typeof document !== "undefined" && document.fonts) await document.fonts.ready;
  }
}
