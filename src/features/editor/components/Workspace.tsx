import { useQueryClient } from "@tanstack/react-query";
import { convertFileSrc } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import {
  AlertTriangle,
  Box,
  ChevronLeft,
  Columns2,
  Library,
  Maximize2,
  Minimize2,
  PanelLeft,
  PanelRight,
  Redo2,
  RotateCcw,
  Save,
  Sparkles,
  Square,
  Undo2,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useReducer, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { ColorSwatchButton } from "@/components/ui/color-picker";
import { GlassCard, GlassPanel } from "@/components/ui/glass";
import { Input } from "@/components/ui/input";
import { Segmented } from "@/components/ui/segmented";
import { Slider } from "@/components/ui/slider";
import { Switch } from "@/components/ui/switch";
import { notify } from "@/components/ui/toast";
import { Tooltip } from "@/components/ui/tooltip";
import { ballApi } from "@/features/ball/api";
import { ballKeys, useBallStatus } from "@/features/ball/queries";
import { decalsApi } from "@/features/decals/api";
import { decalKeys, useDecalStatus } from "@/features/decals/queries";
import { cn } from "@/lib/cn";
import { toAppError } from "@/lib/errors";
import { useGameStatus } from "@/lib/game";
import { isTauri } from "@/lib/ipc";
import { useFx } from "@/stores/fx";
import { useUi } from "@/stores/ui";
import { type EditorBody, editorApi, type ProjectAsset } from "../api";
import { useEditorLayout, workspaceColumns } from "../layout";
import {
  type BaseCoat,
  duplicateLayer,
  type EditorDoc,
  fitImage,
  hasTransform,
  insertLayer,
  type Layer,
  makeFillLayer,
  makeImageLayer,
  makeShapeLayer,
  makeTextLayer,
  modesFor,
  moveLayer,
  newDoc,
  removeLayer,
  reorderTopDown,
  type ShapeKind,
  setTransform,
  type Transform,
  updateLayer,
} from "../model/doc";
import { layerAt, moveBy, scaleTransform, type Vec, wrapDelta } from "../model/geometry";
import {
  canRedo,
  canUndo,
  type History,
  type HistoryAction,
  historyReducer,
  initHistory,
} from "../model/history";
import { ACCENT_PREVIEW, TEAM_PREVIEW } from "../model/zones";
import { editorKeys, useModel } from "../queries";
import { AssetStore } from "../render/assets";
import { type ComposePass, drawUvWireframe, makeCanvas, textAspect } from "../render/compose";
import type { EditorScene, SceneHandlers } from "../render/scene";
import { renderFull, renderThumb, useComposer } from "../render/useComposer";
import { Inspector, type InspectorActions } from "./Inspector";
import { LayersPanel } from "./LayersPanel";
import { PackDialog, type PackMode } from "./PackDialog";
import { type PickFn, UvView } from "./UvView";
import { Viewport3D } from "./Viewport3D";

/** A project open in the editor. */
export interface Session {
  id: string;
  name: string;
  doc: EditorDoc;
  assets: ProjectAsset[];
  /** Saved at least once (else saved on the first change). */
  saved: boolean;
}

interface WorkspaceProps {
  session: Session;
  /** Car body (`null` = ball). */
  body: EditorBody | null;
  modelTarget: string;
  onClose: () => void;
}

/** Skin size when no model tells it (stock decal art and ball are 2048²). */
const DEFAULT_SKIN = { width: 2048, height: 2048 };
const AUTOSAVE_MS = 1200;
const IMAGE_EXTENSIONS = ["png", "jpg", "jpeg", "webp", "gif", "bmp"];

type ViewMode = "3d" | "split" | "2d";

const docReducer = (s: History<EditorDoc>, a: HistoryAction<EditorDoc>) => historyReducer(s, a);

const baseName = (path: string) =>
  path
    .split(/[\\/]/)
    .pop()
    ?.replace(/\.[^.]+$/, "") ?? "";

const isTyping = (el: EventTarget | null) =>
  el instanceof HTMLElement &&
  (el.isContentEditable ||
    ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName) ||
    el.closest("[role=dialog]"));

/** Keeps a text layer's stretch when its text or font changes. */
function refitText(prev: Layer, next: Layer): Layer {
  if (prev.kind !== "text" || next.kind !== "text") return next;
  if (
    prev.text === next.text &&
    prev.font === next.font &&
    prev.weight === next.weight &&
    prev.italic === next.italic
  ) {
    return next;
  }
  const ratio = textAspect(next) / textAspect(prev);
  return { ...next, transform: { ...next.transform, w: next.transform.w * ratio } };
}

export function Workspace({ session, body, modelTarget, onClose }: WorkspaceProps) {
  const { t } = useTranslation("editor");
  const qc = useQueryClient();
  const uiAccent = useFx((s) => s.accents[0]);
  const [hist, dispatch] = useReducer(docReducer, session.doc, initHistory);
  const doc = hist.present;
  const kind = doc.kind;
  const wraps = kind === "ball";
  const modes = modesFor(kind);

  const [name, setName] = useState(session.name);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [placingId, setPlacingId] = useState<string | null>(null);

  // ── Full window and side panels ─────────────────────────────────────
  const focus = useUi((s) => s.focusMode);
  const setUiFocus = useUi((s) => s.setFocusMode);
  const { showLayers, showInspector, toggleLayers, toggleInspector, togglePanels } = useEditorLayout();
  // The window is maximised while the app chrome is hidden, then put back as
  // it was. (Not OS full screen: on this undecorated window it could leave
  // the mouse stuck.)
  const maximisedByUs = useRef(false);
  const setFocus = useCallback(
    (on: boolean) => {
      setUiFocus(on);
      if (!isTauri) return;
      const win = getCurrentWindow();
      if (on) {
        void win
          .isMaximized()
          .then((max) => {
            if (max) return;
            maximisedByUs.current = true;
            return win.maximize();
          })
          .catch(() => undefined);
      } else if (maximisedByUs.current) {
        maximisedByUs.current = false;
        void win.unmaximize().catch(() => undefined);
      }
    },
    [setUiFocus],
  );
  const focusRef = useRef(focus);
  focusRef.current = focus;
  // Leaving the editor (back to projects, another page) leaves full-window mode.
  useEffect(() => () => setFocus(false), [setFocus]);
  const [view, setView] = useState<ViewMode>("split");
  const [pass, setPass] = useState<ComposePass>("preview");
  const [guide, setGuide] = useState(0.35);
  const [showWire, setShowWire] = useState(true);
  const [side, setSide] = useState<"blue" | "orange">("blue");
  const [primary, setPrimary] = useState<string>(TEAM_PREVIEW.blue);
  const [accent, setAccent] = useState(ACCENT_PREVIEW);
  const palette = useMemo(() => ({ team: primary, accent }), [primary, accent]);

  const assets = useMemo(() => {
    const store = new AssetStore();
    store.reset(session.assets);
    return store;
  }, [session.assets]);

  // ── Model (3D) ──────────────────────────────────────────────────────
  const model = useModel(modelTarget);
  const [modelError, setModelError] = useState<unknown>(null);
  const modelInfo = model.data && !modelError ? model.data : null;
  const skin = model.data?.skinSize ?? DEFAULT_SKIN;
  // The ball always has a 3D view (sphere without a model).
  const has3d = wraps || modelInfo !== null;
  const modelPending = !wraps && model.isLoading;
  const effectiveView: ViewMode = has3d ? view : "2d";
  const [template, setTemplate] = useState<HTMLImageElement | null>(null);
  useEffect(() => {
    const path = model.data?.templatePath;
    if (!path) {
      setTemplate(null);
      return;
    }
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.onload = () => setTemplate(img);
    img.onerror = () => setTemplate(null);
    img.src = convertFileSrc(path);
  }, [model.data?.templatePath]);
  const [wireframe, setWireframe] = useState<HTMLCanvasElement | null>(null);
  const onModelLoaded = useCallback(
    (tris: { uv: Float32Array; index: Uint32Array | null }[]) => {
      const size = Math.min(2048, Math.max(skin.width, skin.height));
      const w = Math.round((size * skin.width) / Math.max(skin.width, skin.height));
      const h = Math.round((size * skin.height) / Math.max(skin.width, skin.height));
      const { canvas, ctx } = makeCanvas(w, h);
      ctx.strokeStyle = "rgb(255 255 255 / 0.5)";
      ctx.lineWidth = Math.max(1, w / 2048);
      for (const tri of tris) drawUvWireframe(ctx, tri.uv, tri.index, w, h);
      setWireframe(canvas);
    },
    [skin.width, skin.height],
  );

  const { canvases, version } = useComposer(doc, skin, assets, palette, selectedId, uiAccent);
  const sceneRef = useRef<EditorScene | null>(null);
  const uvPickRef = useRef<PickFn | null>(null);

  // ── Edits ───────────────────────────────────────────────────────────
  const latest = useRef({ doc, selectedId, placingId, skin });
  latest.current = { doc, selectedId, placingId, skin };
  const edit = useCallback(
    (fn: (d: EditorDoc) => EditorDoc, transient = false) => dispatch({ type: "update", fn, transient }),
    [],
  );
  const commit = useCallback(() => dispatch({ type: "commit" }), []);
  const commitTimer = useRef(0);
  const commitSoon = useCallback(() => {
    window.clearTimeout(commitTimer.current);
    commitTimer.current = window.setTimeout(commit, 450);
  }, [commit]);
  useEffect(() => () => window.clearTimeout(commitTimer.current), []);

  const selected = doc.layers.find((l) => l.id === selectedId) ?? null;

  const select = useCallback((id: string | null) => {
    setSelectedId(id);
    setPlacingId(null);
  }, []);

  const addLayer = useCallback(
    (layer: Layer) => {
      edit((d) => insertLayer(d, layer, latest.current.selectedId));
      setSelectedId(layer.id);
    },
    [edit],
  );

  const defaultFlatMode = kind === "ball" ? "fixed" : "accent";

  const importImages = useCallback(
    async (paths: string[], at: Vec | null) => {
      let last: string | null = null;
      for (const [i, path] of paths.entries()) {
        try {
          const asset = await editorApi.importImage(session.id, path);
          assets.add(asset);
          const img = await assets.load(asset.fileName);
          const { skin: s } = latest.current;
          const size = img
            ? fitImage(img.naturalWidth, img.naturalHeight, s.width, s.height)
            : { w: 0.3, h: 0.3 };
          const layer = makeImageLayer(baseName(path) || t("defaults.image"), asset.fileName, size);
          const offset = i * 0.025;
          layer.transform = {
            ...layer.transform,
            x: (at?.x ?? 0.5) + offset,
            y: (at?.y ?? 0.5) + offset,
          };
          addLayer(layer);
          last = layer.id;
        } catch (err) {
          notify.error(err);
        }
      }
      // Picked from the dialog: the next click on the car or the flat view places it.
      if (last && !at) setPlacingId(last);
    },
    [assets, session.id, addLayer, t],
  );

  const pickImages = async () => {
    const picked = await open({
      multiple: true,
      title: t("add.imageTitle"),
      filters: [{ name: t("add.imageFilter"), extensions: IMAGE_EXTENSIONS }],
    });
    if (!picked) return;
    await importImages(Array.isArray(picked) ? picked : [picked], null);
  };

  const addText = () => {
    const layer = makeTextLayer(t("defaults.textLayer"), t("defaults.text"), defaultFlatMode, "#ffffff");
    const aspect = textAspect(layer);
    layer.transform = { ...layer.transform, w: (layer.transform.h * skin.height * aspect) / skin.width };
    addLayer(layer);
  };
  const addShape = (shape: ShapeKind) =>
    addLayer(makeShapeLayer(t(`shape.${shape}`), shape, defaultFlatMode, "#ffffff"));
  const addFill = () => addLayer(makeFillLayer(t("add.fill"), "fixed", "#1b1c22"));

  const actions: InspectorActions = {
    update: (id, fn, transient = false) =>
      edit((d) => updateLayer(d, id, (l) => refitText(l, fn(l))), transient),
    commit,
    commitSoon,
    duplicate: (id) => {
      const src = latest.current.doc.layers.find((l) => l.id === id);
      if (!src) return;
      const copy = duplicateLayer(src, t("layers.copyName", { name: src.name }));
      edit((d) => insertLayer(d, copy, id));
      setSelectedId(copy.id);
    },
    remove: (id) => {
      edit((d) => removeLayer(d, id));
      if (latest.current.selectedId === id) setSelectedId(null);
    },
    move: (id, delta) => edit((d) => moveLayer(d, id, delta)),
    setBase: (base: BaseCoat, transient = false) => edit((d) => ({ ...d, base }), transient),
  };

  const transformSelected = useCallback(
    (id: string, tr: Transform, transient: boolean) => edit((d) => setTransform(d, id, tr), transient),
    [edit],
  );
  const wheelEdit = useCallback(
    (id: string, tr: Transform) => {
      transformSelected(id, tr, true);
      commitSoon();
    },
    [transformSelected, commitSoon],
  );

  const place = useCallback(
    (uv: Vec) => {
      const id = latest.current.placingId;
      if (!id) return;
      edit((d) =>
        updateLayer(d, id, (l) =>
          hasTransform(l) ? { ...l, transform: { ...l.transform, x: uv.x, y: uv.y } } : l,
        ),
      );
      setPlacingId(null);
    },
    [edit],
  );

  // ── 3D interactions ─────────────────────────────────────────────────
  const drag3d = useRef<{ id: string; start: Transform; from: Vec } | null>(null);
  const handlers: SceneHandlers = {
    onPointerDown: ({ uv }) => {
      if (!uv) return false;
      if (latest.current.placingId) {
        place(uv);
        return true;
      }
      const sel = latest.current.doc.layers.find((l) => l.id === latest.current.selectedId);
      if (sel && hasTransform(sel) && sel.visible && !sel.locked) {
        const inside = layerAt({ ...latest.current.doc, layers: [sel] }, uv, skin.width, skin.height, wraps);
        if (inside) {
          drag3d.current = { id: sel.id, start: sel.transform, from: uv };
          return true;
        }
      }
      return false;
    },
    onPointerMove: ({ uv }, dragging) => {
      const scene = sceneRef.current;
      const d = drag3d.current;
      if (dragging && d) {
        if (!uv) return;
        const du = wraps ? wrapDelta(uv.x - d.from.x) : uv.x - d.from.x;
        transformSelected(d.id, moveBy(d.start, du, uv.y - d.from.y, wraps), true);
        return;
      }
      if (!scene) return;
      if (latest.current.placingId) {
        scene.setCursor(uv ? "crosshair" : "default");
        return;
      }
      const over = uv ? layerAt(latest.current.doc, uv, skin.width, skin.height, wraps) : null;
      scene.setCursor(over && over.id === latest.current.selectedId ? "move" : over ? "pointer" : "grab");
    },
    onPointerUp: () => {
      if (drag3d.current) {
        drag3d.current = null;
        commit();
      }
    },
    onClick: ({ uv }) => {
      if (latest.current.placingId) return;
      const hit = uv ? layerAt(latest.current.doc, uv, skin.width, skin.height, wraps) : null;
      select(hit?.id ?? null);
    },
    onWheel: (uv, e) => {
      const sel = latest.current.doc.layers.find((l) => l.id === latest.current.selectedId);
      if (!sel || !hasTransform(sel) || sel.locked || !uv) return false;
      const delta = e.deltaY || e.deltaX;
      if (e.ctrlKey) {
        wheelEdit(sel.id, scaleTransform(sel.transform, delta < 0 ? 1.05 : 1 / 1.05));
        return true;
      }
      if (e.shiftKey) {
        wheelEdit(sel.id, { ...sel.transform, rotation: sel.transform.rotation + (delta < 0 ? -5 : 5) });
        return true;
      }
      return false;
    },
  };

  useEffect(() => {
    sceneRef.current?.setCursor(placingId ? "crosshair" : "grab");
  }, [placingId]);

  // ── Keyboard ────────────────────────────────────────────────────────
  // biome-ignore lint/correctness/useExhaustiveDependencies: handler reads `latest` and stable actions
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "F11") {
        e.preventDefault();
        setFocus(!focusRef.current);
        return;
      }
      if (isTyping(e.target)) return;
      const ctrl = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      const { selectedId: sel, doc: d, skin: s } = latest.current;
      if (ctrl && key === "z" && !e.shiftKey) {
        e.preventDefault();
        dispatch({ type: "undo" });
      } else if (ctrl && (key === "y" || (key === "z" && e.shiftKey))) {
        e.preventDefault();
        dispatch({ type: "redo" });
      } else if (ctrl && key === "s") {
        e.preventDefault();
        void saveRef.current(true);
      } else if (ctrl && e.key === "\\") {
        e.preventDefault();
        togglePanels();
      } else if (ctrl && key === "d" && sel) {
        e.preventDefault();
        actions.duplicate(sel);
      } else if ((e.key === "Delete" || e.key === "Backspace") && sel) {
        e.preventDefault();
        actions.remove(sel);
      } else if (e.key === "Escape") {
        if (latest.current.placingId) setPlacingId(null);
        else if (sel) setSelectedId(null);
        else if (focusRef.current) setFocus(false);
      } else if (e.key.startsWith("Arrow") && sel) {
        const layer = d.layers.find((l) => l.id === sel);
        if (!layer || !hasTransform(layer) || layer.locked) return;
        e.preventDefault();
        const step = e.shiftKey ? 10 : 1;
        const dx = e.key === "ArrowLeft" ? -step : e.key === "ArrowRight" ? step : 0;
        const dy = e.key === "ArrowUp" ? -step : e.key === "ArrowDown" ? step : 0;
        wheelEdit(sel, moveBy(layer.transform, dx / s.width, dy / s.height, wraps));
      } else if ((e.key === "]" || e.key === "[") && sel) {
        actions.move(sel, e.key === "]" ? 1 : -1);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [wraps, wheelEdit, setFocus, togglePanels]);

  // ── Files dropped on the window ─────────────────────────────────────
  const importRef = useRef(importImages);
  importRef.current = importImages;
  useEffect(() => {
    if (!isTauri) return;
    let unlisten: (() => void) | undefined;
    let disposed = false;
    void getCurrentWebview()
      .onDragDropEvent((event) => {
        const p = event.payload;
        if (p.type !== "drop") return;
        const images = p.paths.filter((path) =>
          IMAGE_EXTENSIONS.includes(path.split(".").pop()?.toLowerCase() ?? ""),
        );
        if (images.length === 0) return;
        const dpr = window.devicePixelRatio || 1;
        const x = p.position.x / dpr;
        const y = p.position.y / dpr;
        const at = sceneRef.current?.pick(x, y) ?? uvPickRef.current?.(x, y) ?? null;
        void importRef.current(images, at ?? { x: 0.5, y: 0.5 });
      })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      });
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, []);

  // ── Saving ──────────────────────────────────────────────────────────
  const [saveState, setSaveState] = useState<"idle" | "saving" | "saved" | "error">(
    session.saved ? "saved" : "idle",
  );
  const lastSaved = useRef<{ doc: EditorDoc; name: string } | null>(
    session.saved ? { doc: session.doc, name: session.name } : null,
  );
  const pristine = useMemo(() => newDoc(session.doc.kind, session.doc.bodyId), [session.doc]);
  const projectName = name.trim() || t("defaults.projectName");

  const saveNow = useCallback(
    async (d: EditorDoc, n: string, loud: boolean) => {
      setSaveState("saving");
      try {
        await editorApi.save({ id: session.id, name: n, kind: d.kind, bodyId: d.bodyId, doc: d });
        lastSaved.current = { doc: d, name: n };
        setSaveState("saved");
        const thumb = await renderThumb(d, latest.current.skin, assets, palette);
        await editorApi.saveRender(session.id, "thumb", thumb);
        void qc.invalidateQueries({ queryKey: editorKeys.projects });
        if (loud) notify.success(t("toast.projectSaved", { name: n }));
      } catch (err) {
        setSaveState("error");
        if (loud) notify.error(err);
        throw err;
      }
    },
    [session.id, assets, palette, qc, t],
  );
  const saveRef = useRef<(loud: boolean) => Promise<void>>(async () => undefined);
  saveRef.current = (loud) => saveNow(latest.current.doc, projectName, loud).catch(() => undefined);

  const dirty =
    lastSaved.current === null
      ? doc !== session.doc || name !== session.name
      : lastSaved.current.doc !== doc || lastSaved.current.name !== projectName;
  const untouched =
    lastSaved.current === null && doc.layers.length === 0 && doc.base.mode === pristine.base.mode;

  // Autosave once the gesture is over.
  // biome-ignore lint/correctness/useExhaustiveDependencies: saves the latest state through `saveRef`
  useEffect(() => {
    if (!dirty || untouched || hist.pending !== null) return;
    const timer = window.setTimeout(() => void saveRef.current(false), AUTOSAVE_MS);
    return () => window.clearTimeout(timer);
  }, [doc, projectName, hist.pending]);

  // Leaving the editor saves what is left.
  const leaveRef = useRef<() => void>(() => undefined);
  leaveRef.current = () => {
    if (dirty && !untouched) void saveRef.current(false);
  };
  useEffect(() => () => leaveRef.current(), []);

  // ── Pack: save to the library / apply ───────────────────────────────
  const game = useGameStatus();
  const decalStatus = useDecalStatus();
  const ballStatus = useBallStatus();
  const status = kind === "ball" ? ballStatus.data : decalStatus.data;
  const blocked = !status
    ? null
    : !status.gameFound
      ? t("blocked.game")
      : !status.keysPresent
        ? t("blocked.keys")
        : game.data?.running.running
          ? t("blocked.running")
          : null;
  const [packMode, setPackMode] = useState<PackMode | null>(null);
  const [conflict, setConflict] = useState(false);
  const [busy, setBusy] = useState(false);

  const runPack = async (packName: string, slot: string | null, overwrite: boolean) => {
    if (!packMode) return;
    setBusy(true);
    try {
      const d: EditorDoc = { ...latest.current.doc, pack: { name: packName, slot } };
      if (d.pack?.name !== doc.pack?.name || d.pack?.slot !== doc.pack?.slot) {
        dispatch({ type: "set", value: d });
      }
      await saveNow(d, projectName, false);
      const full = await renderFull(d, latest.current.skin, assets, palette);
      for (const tex of full.textures) await editorApi.saveRender(session.id, tex.role, tex.png);
      const exported = await editorApi.export({ projectId: session.id, name: packName, overwrite });
      void qc.invalidateQueries({
        queryKey: exported.kind === "decal" ? decalKeys.library : ballKeys.library,
      });
      if (packMode === "apply") {
        if (exported.kind === "decal") {
          const s = await decalsApi.apply({ packId: exported.pack.id, target: slot });
          qc.setQueryData(decalKeys.status, s);
          notify.success(
            t("toast.applied", { name: exported.pack.displayName }),
            s.active?.target
              ? t("toast.equipHint", { decal: s.active.target.label, body: s.active.target.bodyName })
              : undefined,
          );
        } else {
          const s = await ballApi.apply(exported.pack.id);
          qc.setQueryData(ballKeys.status, s);
          notify.success(t("toast.applied", { name: exported.pack.displayName }), t("toast.ballHint"));
        }
      } else {
        notify.success(
          t("toast.packSaved", { name: exported.pack.displayName }),
          t(`toast.packHint.${kind}`),
        );
      }
      setPackMode(null);
      setConflict(false);
    } catch (err) {
      const e = toAppError(err);
      if (e.kind === "Conflict") setConflict(true);
      else notify.error(e);
    } finally {
      setBusy(false);
    }
  };

  // ── Layout ──────────────────────────────────────────────────────────
  const placingLayer = doc.layers.find((l) => l.id === placingId) ?? null;
  const show3d = effectiveView !== "2d";
  const show2d = effectiveView !== "3d";
  const uvSource =
    pass === "zones" && canvases.zones ? canvases.zones : pass === "art" ? canvases.art : canvases.preview;

  const paneBar =
    "absolute top-2 left-2 z-10 flex flex-wrap items-center gap-1.5 rounded-[8px] border border-line bg-black/45 p-1 backdrop-blur-md";

  return (
    <div className={cn("flex flex-col gap-3", focus && "h-full")}>
      {/* Toolbar */}
      <GlassPanel className="flex flex-wrap items-center gap-2 p-2">
        <Tooltip content={t("toolbar.back")}>
          <Button size="icon-sm" variant="ghost" aria-label={t("toolbar.back")} onClick={onClose}>
            <ChevronLeft />
          </Button>
        </Tooltip>
        <Input
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder={t("defaults.projectName")}
          maxLength={80}
          className="h-7 w-44 text-[13px] font-medium"
          aria-label={t("toolbar.name")}
        />
        <span className="text-xs text-fg-subtle">
          {kind === "ball" ? t("start.ball") : (body?.bodyName ?? "?")} ·{" "}
          {saveState === "saving"
            ? t("save.saving")
            : saveState === "error"
              ? t("save.error")
              : dirty && !untouched
                ? t("save.pending")
                : lastSaved.current
                  ? t("save.saved")
                  : t("save.new")}
        </span>
        <div className="mx-1 h-5 w-px bg-line" />
        <Tooltip content={t("toolbar.undo")}>
          <Button
            size="icon-sm"
            variant="ghost"
            aria-label={t("toolbar.undo")}
            disabled={!canUndo(hist)}
            onClick={() => dispatch({ type: "undo" })}
          >
            <Undo2 />
          </Button>
        </Tooltip>
        <Tooltip content={t("toolbar.redo")}>
          <Button
            size="icon-sm"
            variant="ghost"
            aria-label={t("toolbar.redo")}
            disabled={!canRedo(hist)}
            onClick={() => dispatch({ type: "redo" })}
          >
            <Redo2 />
          </Button>
        </Tooltip>
        {has3d ? (
          <>
            <div className="mx-1 h-5 w-px bg-line" />
            <Segmented
              size="sm"
              value={view}
              onValueChange={setView}
              options={[
                { value: "3d", label: t("view.3d"), icon: <Box /> },
                { value: "split", label: t("view.split"), icon: <Columns2 /> },
                { value: "2d", label: t("view.2d"), icon: <Square /> },
              ]}
              aria-label={t("view.label")}
            />
          </>
        ) : null}
        <div className="mx-1 h-5 w-px bg-line" />
        <Tooltip content={t("toolbar.layersPanel")}>
          <Button
            size="icon-sm"
            variant={showLayers ? "secondary" : "ghost"}
            aria-label={t("toolbar.layersPanel")}
            aria-pressed={showLayers}
            onClick={toggleLayers}
          >
            <PanelLeft />
          </Button>
        </Tooltip>
        <Tooltip content={t("toolbar.inspectorPanel")}>
          <Button
            size="icon-sm"
            variant={showInspector ? "secondary" : "ghost"}
            aria-label={t("toolbar.inspectorPanel")}
            aria-pressed={showInspector}
            onClick={toggleInspector}
          >
            <PanelRight />
          </Button>
        </Tooltip>
        <Tooltip content={focus ? t("toolbar.exitFullscreen") : t("toolbar.fullscreen")}>
          <Button
            size="icon-sm"
            variant={focus ? "secondary" : "ghost"}
            aria-label={focus ? t("toolbar.exitFullscreen") : t("toolbar.fullscreen")}
            aria-pressed={focus}
            onClick={() => setFocus(!focus)}
          >
            {focus ? <Minimize2 /> : <Maximize2 />}
          </Button>
        </Tooltip>
        <div className="ml-auto flex flex-wrap items-center gap-2">
          <Tooltip content={t("toolbar.saveHint")}>
            <Button
              size="icon-sm"
              variant="ghost"
              aria-label={t("toolbar.save")}
              onClick={() => void saveRef.current(true)}
              loading={saveState === "saving"}
            >
              <Save />
            </Button>
          </Tooltip>
          <Button
            size="sm"
            variant="secondary"
            onClick={() => {
              setConflict(false);
              setPackMode("save");
            }}
          >
            <Library />
            {t("toolbar.savePack")}
          </Button>
          <Button
            size="sm"
            variant="primary"
            onClick={() => {
              setConflict(false);
              setPackMode("apply");
            }}
            title={blocked ?? undefined}
          >
            <Sparkles />
            {t("toolbar.apply")}
          </Button>
        </div>
      </GlassPanel>

      {!has3d && !modelPending ? (
        <div className="flex items-start gap-2.5 rounded-lg border border-warning/25 bg-warning/[0.06] p-3 text-[13px]">
          <AlertTriangle className="mt-0.5 size-4 shrink-0 text-warning" />
          <p className="text-fg-muted">
            {t("model.unavailable")}
            {model.error || modelError ? (
              <span className="mt-0.5 block text-xs text-fg-subtle">
                {toAppError(model.error ?? modelError).message}
              </span>
            ) : null}
          </p>
        </div>
      ) : null}

      <div
        className={cn("grid gap-3", focus ? "min-h-0 flex-1" : "h-[calc(100vh-180px)] min-h-[520px]")}
        style={{ gridTemplateColumns: workspaceColumns(showLayers, showInspector) }}
      >
        <GlassCard interactive={false} className={cn("flex min-h-0 flex-col", !showLayers && "hidden")}>
          <LayersPanel
            layers={doc.layers}
            selectedId={selectedId}
            modes={modes}
            team={primary}
            accent={accent}
            onSelect={select}
            onToggle={(id, key) => edit((d) => updateLayer(d, id, (l) => ({ ...l, [key]: !l[key] })))}
            onReorder={(ids, done) => (done ? commit() : edit((d) => reorderTopDown(d, ids), true))}
            onAddImage={() => void pickImages()}
            onAddText={addText}
            onAddShape={addShape}
            onAddFill={addFill}
          />
        </GlassCard>

        <GlassCard
          interactive={false}
          className={cn("relative grid min-h-0 overflow-hidden", show3d && show2d && "grid-cols-2")}
        >
          {/* Both panes stay mounted (no GLB reload on toggle); a hidden one does not render. */}
          {has3d ? (
            <div className={cn("relative min-h-0 border-line", !show3d && "hidden", show2d && "border-r")}>
              <Viewport3D
                model={modelInfo}
                textures={canvases.scene}
                version={version}
                team={primary}
                accent={accent}
                handlers={handlers}
                sceneRef={sceneRef}
                onLoaded={onModelLoaded}
                onError={(err) => {
                  console.error("[editor] model load failed", err);
                  setModelError(err);
                }}
              />
              <div className={paneBar}>
                {kind === "decal" ? (
                  <>
                    <Segmented
                      size="sm"
                      value={side}
                      onValueChange={(s) => {
                        setSide(s);
                        setPrimary(TEAM_PREVIEW[s]);
                      }}
                      options={[
                        { value: "blue", label: t("preview.blue") },
                        { value: "orange", label: t("preview.orange") },
                      ]}
                      aria-label={t("preview.team")}
                    />
                    <ColorSwatchButton value={primary} onChange={setPrimary} label={t("preview.primary")} />
                    <ColorSwatchButton value={accent} onChange={setAccent} label={t("preview.accent")} />
                  </>
                ) : null}
                <Tooltip content={t("preview.resetView")}>
                  <Button
                    size="icon-sm"
                    variant="ghost"
                    aria-label={t("preview.resetView")}
                    onClick={() => sceneRef.current?.resetView()}
                  >
                    <RotateCcw />
                  </Button>
                </Tooltip>
              </div>
              <p className="pointer-events-none absolute bottom-2 left-2 text-[11px] text-fg-subtle">
                {t("preview.hint3d")}
              </p>
            </div>
          ) : null}
          <div className={cn("relative min-h-0", !show2d && "hidden")}>
            <UvView
              doc={doc}
              texW={skin.width}
              texH={skin.height}
              wraps={wraps}
              source={uvSource}
              version={version}
              template={template}
              guideOpacity={guide}
              wireframe={showWire ? wireframe : null}
              selectedId={selectedId}
              placing={placingId !== null}
              accent={uiAccent}
              onSelect={select}
              onTransform={transformSelected}
              onCommit={commit}
              onPlace={place}
              onWheelEdit={wheelEdit}
              pickRef={uvPickRef}
            />
            <div className={paneBar}>
              {kind === "decal" ? (
                <Segmented
                  size="sm"
                  value={pass}
                  onValueChange={setPass}
                  options={[
                    { value: "preview", label: t("flat.result") },
                    { value: "art", label: t("flat.art") },
                    { value: "zones", label: t("flat.zones") },
                  ]}
                  aria-label={t("flat.pass")}
                />
              ) : null}
              {template ? (
                <label className="flex items-center gap-1.5 px-1.5 text-[11px] text-fg-muted">
                  {t("flat.guide")}
                  <Slider
                    className="w-16"
                    min={0}
                    max={100}
                    value={[Math.round(guide * 100)]}
                    onValueChange={([v]) => setGuide((v ?? 0) / 100)}
                    aria-label={t("flat.guide")}
                  />
                </label>
              ) : null}
              {wireframe ? (
                <label className="flex items-center gap-1.5 px-1.5 text-[11px] text-fg-muted">
                  {t("flat.mesh")}
                  <Switch checked={showWire} onCheckedChange={setShowWire} aria-label={t("flat.mesh")} />
                </label>
              ) : null}
            </div>
            <p className="pointer-events-none absolute bottom-2 left-2 text-[11px] text-fg-subtle">
              {t("flat.hint")}
            </p>
          </div>

          {placingLayer ? (
            <div className="absolute inset-x-0 bottom-3 z-10 flex justify-center">
              <p className="rounded-[8px] border border-[color-mix(in_oklab,var(--color-accent)_50%,transparent)] bg-black/60 px-3 py-1.5 text-xs backdrop-blur-md">
                {t("place.hint", { name: placingLayer.name })}
              </p>
            </div>
          ) : null}
        </GlassCard>

        <GlassCard interactive={false} className={cn("flex min-h-0 flex-col", !showInspector && "hidden")}>
          <div className="flex items-center justify-between px-3 pt-3 pb-1">
            <h2 className="text-[13px] font-semibold">
              {selected ? t("inspector.title") : t("inspector.documentTitle")}
            </h2>
          </div>
          <Inspector
            layer={selected}
            base={doc.base}
            modes={modes}
            aspect={skin.width / skin.height}
            actions={actions}
          />
        </GlassCard>
      </div>

      <PackDialog
        open={packMode !== null}
        mode={packMode ?? "save"}
        kind={kind}
        defaultName={doc.pack?.name ?? projectName}
        slots={body?.slots ?? []}
        defaultSlot={doc.pack?.slot ?? null}
        blocked={blocked}
        busy={busy}
        conflict={conflict}
        onConfirm={(n, slot, overwrite) => void runPack(n, slot, overwrite)}
        onClose={() => {
          setPackMode(null);
          setConflict(false);
        }}
      />
    </div>
  );
}
