import { convertFileSrc } from "@tauri-apps/api/core";
import { type RefObject, useEffect, useRef } from "react";
import { GLTFLoader } from "three/examples/jsm/loaders/GLTFLoader.js";
import type { ModelInfo } from "../api";
import { EditorScene, type SceneHandlers, type SceneTextures } from "../render/scene";

interface Viewport3DProps {
  /** GLB to show; `null` = the sphere (ball without a model). */
  model: ModelInfo | null;
  textures: SceneTextures;
  /** Bumped when the canvases were redrawn. */
  version: number;
  team: string;
  accent: string;
  handlers: SceneHandlers;
  sceneRef: RefObject<EditorScene | null>;
  /** The GLB loaded (with the body's UV triangles for the 2D guide). */
  onLoaded: (uv: { uv: Float32Array; index: Uint32Array | null }[]) => void;
  onError: (err: unknown) => void;
}

/** Contained three.js viewport (renders on demand, see `EditorScene`). */
export function Viewport3D({
  model,
  textures,
  version,
  team,
  accent,
  handlers,
  sceneRef,
  onLoaded,
  onError,
}: Viewport3DProps) {
  const box = useRef<HTMLDivElement>(null);
  const latest = useRef({ handlers, onLoaded, onError });
  latest.current = { handlers, onLoaded, onError };

  // One scene per set of canvases (they change with the texture size).
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const scene = new EditorScene(el, textures, {
      onPointerDown: (p) => latest.current.handlers.onPointerDown(p),
      onPointerMove: (p, d) => latest.current.handlers.onPointerMove(p, d),
      onPointerUp: (p) => latest.current.handlers.onPointerUp(p),
      onClick: (p) => latest.current.handlers.onClick(p),
      onWheel: (uv, e) => latest.current.handlers.onWheel(uv, e),
    });
    (sceneRef as { current: EditorScene | null }).current = scene;
    return () => {
      (sceneRef as { current: EditorScene | null }).current = null;
      scene.dispose();
    };
  }, [textures, sceneRef]);

  // Model: the GLB, or the sphere (again for every new scene).
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new `textures` means a new scene
  useEffect(() => {
    const scene = sceneRef.current;
    if (!scene) return;
    if (!model) {
      scene.setModel(null);
      latest.current.onLoaded(scene.uvTriangles());
      return;
    }
    let cancelled = false;
    new GLTFLoader()
      .loadAsync(convertFileSrc(model.glbPath))
      .then((gltf) => {
        if (cancelled || sceneRef.current !== scene) return;
        scene.setModel(gltf.scene);
        latest.current.onLoaded(scene.uvTriangles());
      })
      .catch((err: unknown) => {
        if (!cancelled) latest.current.onError(err);
      });
    return () => {
      cancelled = true;
    };
  }, [model, sceneRef, textures]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` signals redrawn canvases
  useEffect(() => {
    sceneRef.current?.texturesChanged();
  }, [version, sceneRef]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: a new `textures` means a new scene
  useEffect(() => {
    sceneRef.current?.setColors(team, accent);
  }, [team, accent, sceneRef, textures]);

  return <div ref={box} className="absolute inset-0" />;
}
