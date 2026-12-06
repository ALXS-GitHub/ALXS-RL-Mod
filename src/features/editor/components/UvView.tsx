import {
  type PointerEvent as ReactPointerEvent,
  type RefObject,
  useCallback,
  useEffect,
  useRef,
} from "react";
import type { EditorDoc, Transform } from "../model/doc";
import { hasTransform } from "../model/doc";
import {
  corners,
  type Handle,
  handleAt,
  handlePoints,
  layerAt,
  moveBy,
  resizeTransform,
  rotateTransform,
  scaleTransform,
  snapCenter,
  snapTargets,
  type Vec,
  wrapUnit,
} from "../model/geometry";

/** Screen-pixel sizes of the manipulation UI. */
const HANDLE = 7;
const HIT = 9;
const ROTATE_OFFSET = 22;
const SNAP = 6;

export type PickFn = (clientX: number, clientY: number) => Vec | null;

interface UvViewProps {
  doc: EditorDoc;
  /** Native texture size (UI maths); the source canvas may be smaller. */
  texW: number;
  texH: number;
  wraps: boolean;
  source: HTMLCanvasElement;
  version: number;
  template: HTMLImageElement | null;
  guideOpacity: number;
  wireframe: HTMLCanvasElement | null;
  selectedId: string | null;
  placing: boolean;
  accent: string;
  onSelect: (id: string | null) => void;
  onTransform: (id: string, t: Transform, transient: boolean) => void;
  onCommit: () => void;
  onPlace: (uv: Vec) => void;
  /** Wheel edits (scale/rotate) of the selected layer: transient, committed later. */
  onWheelEdit: (id: string, t: Transform) => void;
  pickRef: RefObject<PickFn | null>;
}

type Gesture =
  | { kind: "move"; id: string; start: Transform; from: Vec; screen: Vec }
  | { kind: "resize"; id: string; start: Transform; handle: Exclude<Handle, "rotate"> }
  | { kind: "rotate"; id: string; start: Transform; from: Vec }
  | { kind: "pan"; screen: Vec; pan: Vec };

const CURSORS: Record<Handle, string> = {
  nw: "nwse-resize",
  se: "nwse-resize",
  ne: "nesw-resize",
  sw: "nesw-resize",
  n: "ns-resize",
  s: "ns-resize",
  e: "ew-resize",
  w: "ew-resize",
  rotate: "grab",
};

/**
 * Flat view of the texture (UV space): the composed result, the template
 * and the mesh's UV wireframe as guides, and direct manipulation of the
 * selected layer (move with centre snapping, resize, rotate). Wheel zooms,
 * right/middle drag pans, double-click fits.
 */
export function UvView(props: UvViewProps) {
  const wrap = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const view = useRef({ zoom: 1, panX: 0, panY: 0, fitted: false });
  const gesture = useRef<Gesture | null>(null);
  const guides = useRef<{ x: number | null; y: number | null }>({ x: null, y: null });
  const frame = useRef(0);
  const latest = useRef(props);
  latest.current = props;

  const fitView = useCallback(() => {
    const el = wrap.current;
    if (!el) return;
    const { texW, texH } = latest.current;
    const zoom = Math.min(el.clientWidth / texW, el.clientHeight / texH) * 0.92;
    view.current = {
      zoom,
      panX: (el.clientWidth - texW * zoom) / 2,
      panY: (el.clientHeight - texH * zoom) / 2,
      fitted: true,
    };
  }, []);

  const draw = useCallback(() => {
    frame.current = 0;
    const el = canvas.current;
    const box = wrap.current;
    if (!el || !box) return;
    const p = latest.current;
    const dpr = window.devicePixelRatio || 1;
    const cw = box.clientWidth;
    const ch = box.clientHeight;
    if (cw === 0 || ch === 0) return;
    if (el.width !== Math.round(cw * dpr) || el.height !== Math.round(ch * dpr)) {
      el.width = Math.round(cw * dpr);
      el.height = Math.round(ch * dpr);
    }
    if (!view.current.fitted) fitView();
    const { zoom, panX, panY } = view.current;
    const ctx = el.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, cw, ch);
    const tw = p.texW * zoom;
    const th = p.texH * zoom;

    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = "high";
    ctx.drawImage(p.source, panX, panY, tw, th);
    if (p.wraps) {
      // Neighbouring copies, dimmed: the ball's texture wraps around.
      ctx.globalAlpha = 0.25;
      ctx.drawImage(p.source, panX - tw, panY, tw, th);
      ctx.drawImage(p.source, panX + tw, panY, tw, th);
      ctx.globalAlpha = 1;
    }
    if (p.template && p.guideOpacity > 0) {
      ctx.globalAlpha = p.guideOpacity;
      ctx.drawImage(p.template, panX, panY, tw, th);
      ctx.globalAlpha = 1;
    }
    if (p.wireframe) {
      ctx.globalAlpha = 0.55;
      ctx.drawImage(p.wireframe, panX, panY, tw, th);
      ctx.globalAlpha = 1;
    }
    ctx.strokeStyle = "rgb(255 255 255 / 0.14)";
    ctx.lineWidth = 1;
    ctx.strokeRect(panX - 0.5, panY - 0.5, tw + 1, th + 1);

    const toScreen = (v: Vec): Vec => ({ x: panX + v.x * zoom, y: panY + v.y * zoom });

    // Snapping guides.
    ctx.strokeStyle = p.accent;
    ctx.setLineDash([4, 4]);
    if (guides.current.x !== null) {
      const x = panX + guides.current.x * tw;
      ctx.beginPath();
      ctx.moveTo(x, panY);
      ctx.lineTo(x, panY + th);
      ctx.stroke();
    }
    if (guides.current.y !== null) {
      const y = panY + guides.current.y * th;
      ctx.beginPath();
      ctx.moveTo(panX, y);
      ctx.lineTo(panX + tw, y);
      ctx.stroke();
    }
    ctx.setLineDash([]);

    const sel = p.doc.layers.find((l) => l.id === p.selectedId);
    if (sel && hasTransform(sel) && sel.visible) {
      const t = sel.transform;
      const pts = corners(t, p.texW, p.texH).map(toScreen);
      ctx.strokeStyle = p.accent;
      ctx.lineWidth = 1.25;
      ctx.beginPath();
      for (const [i, q] of pts.entries()) {
        if (i === 0) ctx.moveTo(q.x, q.y);
        else ctx.lineTo(q.x, q.y);
      }
      ctx.closePath();
      ctx.stroke();
      if (!sel.locked) {
        const hp = handlePoints(t, p.texW, p.texH, ROTATE_OFFSET / zoom);
        const top = toScreen(hp.n);
        const knob = toScreen(hp.rotate);
        ctx.beginPath();
        ctx.moveTo(top.x, top.y);
        ctx.lineTo(knob.x, knob.y);
        ctx.stroke();
        for (const [h, q] of Object.entries(hp) as [Handle, Vec][]) {
          const s = toScreen(q);
          ctx.fillStyle = "#ffffff";
          ctx.beginPath();
          if (h === "rotate") ctx.arc(s.x, s.y, HANDLE / 2 + 0.5, 0, Math.PI * 2);
          else ctx.rect(s.x - HANDLE / 2, s.y - HANDLE / 2, HANDLE, HANDLE);
          ctx.fill();
          ctx.stroke();
        }
      }
    }
  }, [fitView]);

  const requestDraw = useCallback(() => {
    if (!frame.current) frame.current = requestAnimationFrame(draw);
  }, [draw]);

  useEffect(() => {
    const box = wrap.current;
    if (!box) return;
    const ro = new ResizeObserver(() => {
      view.current.fitted = false;
      requestDraw();
    });
    ro.observe(box);
    return () => {
      ro.disconnect();
      cancelAnimationFrame(frame.current);
      frame.current = 0;
    };
  }, [requestDraw]);

  // Redraw on every relevant prop change.
  // biome-ignore lint/correctness/useExhaustiveDependencies: these props are read through `latest`
  useEffect(() => {
    requestDraw();
  }, [
    props.version,
    props.doc,
    props.selectedId,
    props.template,
    props.guideOpacity,
    props.wireframe,
    props.accent,
    requestDraw,
  ]);

  // A new texture size (model loaded): fit again.
  // biome-ignore lint/correctness/useExhaustiveDependencies: refit on size change only
  useEffect(() => {
    view.current.fitted = false;
    requestDraw();
  }, [props.texW, props.texH]);

  const toTex = useCallback((clientX: number, clientY: number): Vec => {
    const rect = canvas.current?.getBoundingClientRect();
    const { zoom, panX, panY } = view.current;
    return {
      x: (clientX - (rect?.left ?? 0) - panX) / zoom,
      y: (clientY - (rect?.top ?? 0) - panY) / zoom,
    };
  }, []);

  // Drop target for files dragged onto the window.
  useEffect(() => {
    const ref = props.pickRef as { current: PickFn | null };
    ref.current = (x, y) => {
      const rect = canvas.current?.getBoundingClientRect();
      if (!rect || x < rect.left || x > rect.right || y < rect.top || y > rect.bottom) return null;
      const p = toTex(x, y);
      const { texW, texH, wraps } = latest.current;
      const uv = { x: p.x / texW, y: p.y / texH };
      if (uv.y < 0 || uv.y > 1 || (!wraps && (uv.x < 0 || uv.x > 1))) return null;
      return { x: wraps ? wrapUnit(uv.x) : uv.x, y: uv.y };
    };
    return () => {
      ref.current = null;
    };
  }, [props.pickRef, toTex]);

  const selected = () => {
    const p = latest.current;
    const l = p.doc.layers.find((x) => x.id === p.selectedId);
    return l && hasTransform(l) && l.visible && !l.locked ? l : null;
  };

  const onPointerDown = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    const p = latest.current;
    const el = e.currentTarget;
    if (e.button === 1 || e.button === 2) {
      gesture.current = {
        kind: "pan",
        screen: { x: e.clientX, y: e.clientY },
        pan: { x: view.current.panX, y: view.current.panY },
      };
      el.setPointerCapture(e.pointerId);
      e.preventDefault();
      return;
    }
    if (e.button !== 0) return;
    const pt = toTex(e.clientX, e.clientY);
    if (p.placing) {
      p.onPlace({ x: pt.x / p.texW, y: pt.y / p.texH });
      return;
    }
    const zoom = view.current.zoom;
    const sel = selected();
    if (sel) {
      const h = handleAt(sel.transform, p.texW, p.texH, pt, HIT / zoom, ROTATE_OFFSET / zoom);
      if (h) {
        gesture.current =
          h === "rotate"
            ? { kind: "rotate", id: sel.id, start: sel.transform, from: pt }
            : { kind: "resize", id: sel.id, start: sel.transform, handle: h };
        el.setPointerCapture(e.pointerId);
        return;
      }
    }
    const uv = { x: pt.x / p.texW, y: pt.y / p.texH };
    // The selected layer keeps priority under the pointer (drag it out from under others).
    const hit =
      sel && layerAt({ ...p.doc, layers: [sel] }, uv, p.texW, p.texH, p.wraps)
        ? sel
        : layerAt(p.doc, uv, p.texW, p.texH, p.wraps);
    if (hit && hasTransform(hit)) {
      p.onSelect(hit.id);
      gesture.current = {
        kind: "move",
        id: hit.id,
        start: hit.transform,
        from: pt,
        screen: { x: e.clientX, y: e.clientY },
      };
      el.setPointerCapture(e.pointerId);
    } else {
      p.onSelect(null);
    }
  };

  const onPointerMove = (e: ReactPointerEvent<HTMLCanvasElement>) => {
    const p = latest.current;
    const g = gesture.current;
    const el = e.currentTarget;
    const pt = toTex(e.clientX, e.clientY);
    if (!g) {
      // Hover feedback.
      const zoom = view.current.zoom;
      const sel = selected();
      const h = sel ? handleAt(sel.transform, p.texW, p.texH, pt, HIT / zoom, ROTATE_OFFSET / zoom) : null;
      const over = layerAt(p.doc, { x: pt.x / p.texW, y: pt.y / p.texH }, p.texW, p.texH, p.wraps);
      el.style.cursor = p.placing ? "crosshair" : h ? CURSORS[h] : over ? "move" : "default";
      return;
    }
    if (g.kind === "pan") {
      view.current.panX = g.pan.x + e.clientX - g.screen.x;
      view.current.panY = g.pan.y + e.clientY - g.screen.y;
      requestDraw();
      return;
    }
    if (g.kind === "move") {
      let dx = (pt.x - g.from.x) / p.texW;
      let dy = (pt.y - g.from.y) / p.texH;
      if (e.shiftKey) {
        // Constrain to the main axis of the drag.
        if (Math.abs(e.clientX - g.screen.x) > Math.abs(e.clientY - g.screen.y)) dy = 0;
        else dx = 0;
      }
      let next = moveBy(g.start, dx, dy, false);
      guides.current = { x: null, y: null };
      if (!e.altKey) {
        const { xs, ys } = snapTargets(p.doc, g.id);
        const zoom = view.current.zoom;
        const s = snapCenter(next.x, next.y, xs, ys, SNAP / zoom / p.texW, SNAP / zoom / p.texH);
        next = { ...next, x: s.x, y: s.y };
        guides.current = { x: s.guideX, y: s.guideY };
      }
      if (p.wraps) next = { ...next, x: wrapUnit(next.x) };
      p.onTransform(g.id, next, true);
      return;
    }
    if (g.kind === "resize") {
      const corner = g.handle.length === 2;
      const next = resizeTransform(g.start, g.handle, pt, p.texW, p.texH, {
        keepAspect: corner ? !e.shiftKey : e.shiftKey,
        fromCenter: e.altKey,
      });
      p.onTransform(g.id, next, true);
      return;
    }
    p.onTransform(g.id, rotateTransform(g.start, g.from, pt, p.texW, p.texH, e.shiftKey ? 15 : null), true);
  };

  const onPointerUp = () => {
    const g = gesture.current;
    gesture.current = null;
    guides.current = { x: null, y: null };
    if (g && g.kind !== "pan") latest.current.onCommit();
    requestDraw();
  };

  // Wheel: zoom (plain), scale (Ctrl) or rotate (Shift) the selected layer.
  // biome-ignore lint/correctness/useExhaustiveDependencies: handlers read `latest`
  useEffect(() => {
    const el = canvas.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      const p = latest.current;
      const delta = e.deltaY || e.deltaX;
      const sel = selected();
      if (sel && (e.ctrlKey || e.shiftKey)) {
        const t = e.ctrlKey
          ? scaleTransform(sel.transform, delta < 0 ? 1.05 : 1 / 1.05)
          : { ...sel.transform, rotation: sel.transform.rotation + (delta < 0 ? -5 : 5) };
        p.onWheelEdit(sel.id, t);
        return;
      }
      const rect = el.getBoundingClientRect();
      const mx = e.clientX - rect.left;
      const my = e.clientY - rect.top;
      const v = view.current;
      const factor = Math.exp(-delta * 0.0015);
      const zoom = Math.min(40, Math.max(0.05, v.zoom * factor));
      v.panX = mx - ((mx - v.panX) / v.zoom) * zoom;
      v.panY = my - ((my - v.panY) / v.zoom) * zoom;
      v.zoom = zoom;
      requestDraw();
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [requestDraw]);

  return (
    <div ref={wrap} className="relative h-full w-full overflow-hidden">
      <canvas
        ref={canvas}
        className="absolute inset-0 h-full w-full touch-none"
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
        onContextMenu={(e) => e.preventDefault()}
        onDoubleClick={(e) => {
          const p = latest.current;
          const pt = toTex(e.clientX, e.clientY);
          if (!layerAt(p.doc, { x: pt.x / p.texW, y: pt.y / p.texH }, p.texW, p.texH, p.wraps)) {
            fitView();
            requestDraw();
          }
        }}
      />
    </div>
  );
}
