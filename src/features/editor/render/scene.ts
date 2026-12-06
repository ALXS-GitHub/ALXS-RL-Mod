import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { RoomEnvironment } from "three/examples/jsm/environments/RoomEnvironment.js";
import type { Vec } from "../model/geometry";
import { ZONE_SHADER } from "../model/zones";

/**
 * The editor's 3D viewport: a car (GLB from `models_get`) or the ball, with
 * the body material combining the live art + zone textures like the game.
 *
 * Model contract (src-tauri/src/models/): glTF, Y up, metres, car front
 * towards +Z, ground at y = 0; primitives grouped by material whose name is
 * a role (`body` = paintable, TEXCOORD_0 = decal skin UV; `chassis`,
 * `glass`, `lights`, `wheel`, `other`). glTF UVs start top-left, like our
 * canvases: textures use `flipY = false` and a hit's UV is the texture UV.
 *
 * Renders on demand only (camera move, texture update, resize): no loop
 * runs while the view is idle.
 */

export interface SceneTextures {
  art: HTMLCanvasElement;
  /** `null` = no zones (ball): plain texture. */
  zones: HTMLCanvasElement | null;
  overlay: HTMLCanvasElement;
}

export interface PointerInfo {
  uv: Vec | null;
  event: PointerEvent;
}

export interface SceneHandlers {
  /** Return `true` to take the gesture (the camera does not orbit). */
  onPointerDown: (p: PointerInfo) => boolean;
  onPointerMove: (p: PointerInfo, dragging: boolean) => void;
  onPointerUp: (p: PointerInfo) => void;
  /** A click without camera movement. */
  onClick: (p: PointerInfo) => void;
  /** Return `true` to take the wheel (no zoom). */
  onWheel: (uv: Vec | null, event: WheelEvent) => boolean;
}

const BODY_ROLE = "body";

function canvasTexture(canvas: HTMLCanvasElement, color: boolean): THREE.CanvasTexture {
  const tex = new THREE.CanvasTexture(canvas);
  tex.flipY = false;
  tex.colorSpace = color ? THREE.SRGBColorSpace : THREE.NoColorSpace;
  tex.wrapS = THREE.RepeatWrapping;
  tex.wrapT = THREE.ClampToEdgeWrapping;
  tex.generateMipmaps = true;
  tex.minFilter = THREE.LinearMipmapLinearFilter;
  return tex;
}

/** UVs of a sphere with the glTF origin (top-left). */
export function sphereGeometry(): THREE.BufferGeometry {
  const geo = new THREE.SphereGeometry(0.92, 128, 96);
  const uv = geo.getAttribute("uv");
  for (let i = 0; i < uv.count; i++) uv.setY(i, 1 - uv.getY(i));
  uv.needsUpdate = true;
  return geo;
}

function roleOf(material: THREE.Material): string {
  return material.name.toLowerCase();
}

export class EditorScene {
  private renderer: THREE.WebGLRenderer;
  private scene = new THREE.Scene();
  private camera = new THREE.PerspectiveCamera(32, 1, 0.01, 100);
  private controls: OrbitControls;
  private raycaster = new THREE.Raycaster();
  private model: THREE.Object3D | null = null;
  private bodyMeshes: THREE.Mesh[] = [];
  private bodyMaterial: THREE.MeshStandardMaterial;
  private textures: { art: THREE.CanvasTexture; zones: THREE.Texture; overlay: THREE.CanvasTexture };
  private uniforms = {
    zonesMap: { value: null as THREE.Texture | null },
    overlayMap: { value: null as THREE.Texture | null },
    teamColor: { value: new THREE.Color("#1f6dff") },
    accentColor: { value: new THREE.Color("#e8e8e8") },
  };
  private home = { position: new THREE.Vector3(3, 1.6, 4), target: new THREE.Vector3() };
  private frame = 0;
  private resizeObserver: ResizeObserver;
  /** Camera still on its home framing (no orbit/zoom since the last reset). */
  private atHome = true;
  private disposed = false;
  private down: { x: number; y: number; taken: boolean; moved: boolean } | null = null;
  private cleanup: (() => void)[] = [];

  constructor(
    private container: HTMLElement,
    textures: SceneTextures,
    private handlers: SceneHandlers,
  ) {
    this.renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true, preserveDrawingBuffer: false });
    this.renderer.setPixelRatio(Math.min(window.devicePixelRatio, 2));
    this.renderer.toneMapping = THREE.NeutralToneMapping;
    this.renderer.outputColorSpace = THREE.SRGBColorSpace;
    this.renderer.setClearColor(0x000000, 0);
    const canvas = this.renderer.domElement;
    canvas.style.display = "block";
    canvas.style.width = "100%";
    canvas.style.height = "100%";
    canvas.style.touchAction = "none";
    container.appendChild(canvas);

    const pmrem = new THREE.PMREMGenerator(this.renderer);
    const room = new RoomEnvironment();
    this.scene.environment = pmrem.fromScene(room, 0.04).texture;
    room.dispose();
    pmrem.dispose();
    const key = new THREE.DirectionalLight(0xffffff, 1.4);
    key.position.set(3, 5, 4);
    this.scene.add(key);
    this.scene.add(new THREE.HemisphereLight(0xdde4ff, 0x20222a, 0.5));

    const aniso = this.renderer.capabilities.getMaxAnisotropy();
    const art = canvasTexture(textures.art, true);
    art.anisotropy = aniso;
    let zones: THREE.Texture;
    if (textures.zones) {
      const z = canvasTexture(textures.zones, false);
      z.anisotropy = aniso;
      zones = z;
    } else {
      const black = new THREE.DataTexture(new Uint8Array([0, 0, 0, 255]), 1, 1);
      black.needsUpdate = true;
      zones = black;
    }
    const overlay = canvasTexture(textures.overlay, true);
    this.textures = { art, zones, overlay };
    this.uniforms.zonesMap.value = zones;
    this.uniforms.overlayMap.value = overlay;

    this.bodyMaterial = new THREE.MeshStandardMaterial({
      map: art,
      roughness: 0.36,
      metalness: 0.12,
      envMapIntensity: 0.9,
    });
    this.bodyMaterial.onBeforeCompile = (shader) => {
      Object.assign(shader.uniforms, this.uniforms);
      shader.fragmentShader = shader.fragmentShader
        .replace(
          "#include <common>",
          "#include <common>\nuniform sampler2D zonesMap;\nuniform sampler2D overlayMap;\nuniform vec3 teamColor;\nuniform vec3 accentColor;",
        )
        .replace("#include <map_fragment>", ZONE_SHADER);
    };
    this.bodyMaterial.customProgramCacheKey = () => "alxs-editor-body";

    // Our listeners first: they decide whether the camera may orbit.
    this.listen(canvas, "pointerdown", (e) => this.onDown(e as PointerEvent));
    this.listen(canvas, "pointermove", (e) => this.onMove(e as PointerEvent));
    this.listen(canvas, "pointerup", (e) => this.onUp(e as PointerEvent));
    this.listen(canvas, "pointercancel", (e) => this.onUp(e as PointerEvent));
    this.listen(canvas, "wheel", (e) => this.onWheel(e as WheelEvent), { passive: false });

    this.controls = new OrbitControls(this.camera, canvas);
    this.controls.enablePan = true;
    this.controls.screenSpacePanning = true;
    this.controls.zoomSpeed = 0.8;
    this.controls.rotateSpeed = 0.7;
    this.controls.addEventListener("change", () => this.requestRender());
    this.controls.addEventListener("start", () => {
      this.atHome = false;
    });

    this.resizeObserver = new ResizeObserver(() => this.resize());
    this.resizeObserver.observe(container);
    this.resize();
  }

  private listen(
    target: EventTarget,
    type: string,
    fn: (e: Event) => void,
    options?: AddEventListenerOptions,
  ) {
    target.addEventListener(type, fn, options);
    this.cleanup.push(() => target.removeEventListener(type, fn, options));
  }

  /** Shows a loaded glTF scene (`null` = the sphere, for the ball). */
  setModel(root: THREE.Object3D | null) {
    if (this.model) {
      this.scene.remove(this.model);
      disposeObject(this.model, this.bodyMaterial);
    }
    const model = root ?? new THREE.Mesh(sphereGeometry(), this.bodyMaterial);
    if (root) this.applyMaterials(root);
    else this.bodyMeshes = [model as THREE.Mesh];
    this.model = model;
    this.scene.add(model);
    this.frameModel();
    this.requestRender();
  }

  private applyMaterials(root: THREE.Object3D) {
    const meshes: THREE.Mesh[] = [];
    root.traverse((o) => {
      if (o instanceof THREE.Mesh) meshes.push(o);
    });
    const isBody = (m: THREE.Mesh) =>
      (Array.isArray(m.material) ? m.material : [m.material]).some((mat) => roleOf(mat) === BODY_ROLE);
    let body = meshes.filter(isBody);
    // A model without roles: paint every mesh.
    if (body.length === 0) body = meshes;
    for (const m of meshes) {
      if (body.includes(m)) {
        m.material = this.bodyMaterial;
        continue;
      }
      for (const mat of Array.isArray(m.material) ? m.material : [m.material]) {
        if (!(mat instanceof THREE.MeshStandardMaterial)) continue;
        switch (roleOf(mat)) {
          case "glass":
            mat.transparent = true;
            mat.opacity = Math.min(mat.opacity, 0.45);
            mat.roughness = 0.05;
            mat.metalness = 0.6;
            if (!mat.map) mat.color.set("#0b0e14");
            break;
          case "lights":
            if (!mat.emissiveMap) mat.emissive.set("#fff3e0");
            mat.emissiveIntensity = 0.6;
            break;
          case "chassis":
          case "wheel":
            if (!mat.map) mat.color.set("#1c1e24");
            mat.roughness = Math.max(mat.roughness, 0.55);
            break;
        }
      }
    }
    this.bodyMeshes = body;
  }

  private frameModel() {
    if (!this.model) return;
    const box = new THREE.Box3().setFromObject(this.model);
    const sphere = box.getBoundingSphere(new THREE.Sphere());
    const r = Math.max(sphere.radius, 0.1);
    // Fit the bounding sphere in the narrower of the two fields of view, so a
    // tall, narrow pane (split view) does not crop the car.
    const vHalf = THREE.MathUtils.degToRad(this.camera.fov / 2);
    const hHalf = Math.atan(Math.tan(vHalf) * this.camera.aspect);
    const dist = (r / Math.sin(Math.min(vHalf, hHalf))) * 1.04;
    const dir = new THREE.Vector3(0.62, 0.36, 0.7).normalize();
    this.home.target.copy(sphere.center);
    this.home.position.copy(sphere.center).addScaledVector(dir, dist);
    this.camera.near = Math.max(0.005, dist / 100);
    this.camera.far = dist * 20;
    this.camera.updateProjectionMatrix();
    this.controls.minDistance = r * 0.6;
    this.controls.maxDistance = dist * 4;
    this.resetView();
  }

  resetView() {
    this.atHome = true;
    this.camera.position.copy(this.home.position);
    this.controls.target.copy(this.home.target);
    this.controls.update();
    this.requestRender();
  }

  setColors(team: string, accent: string) {
    this.uniforms.teamColor.value.set(team);
    this.uniforms.accentColor.value.set(accent);
    this.requestRender();
  }

  /** The canvases changed: upload them and redraw. */
  texturesChanged(which: { art?: boolean; zones?: boolean; overlay?: boolean } = {}) {
    const all = !which.art && !which.zones && !which.overlay;
    if (all || which.art) this.textures.art.needsUpdate = true;
    if ((all || which.zones) && this.textures.zones instanceof THREE.CanvasTexture) {
      this.textures.zones.needsUpdate = true;
    }
    if (all || which.overlay) this.textures.overlay.needsUpdate = true;
    this.requestRender();
  }

  /** UV of the body under a client point, if any. */
  pick(clientX: number, clientY: number): Vec | null {
    const rect = this.renderer.domElement.getBoundingClientRect();
    if (rect.width === 0 || clientX < rect.left || clientX > rect.right) return null;
    if (clientY < rect.top || clientY > rect.bottom) return null;
    const ndc = new THREE.Vector2(
      ((clientX - rect.left) / rect.width) * 2 - 1,
      -((clientY - rect.top) / rect.height) * 2 + 1,
    );
    this.raycaster.setFromCamera(ndc, this.camera);
    const hit = this.raycaster.intersectObjects(this.bodyMeshes, false)[0];
    return hit?.uv ? { x: hit.uv.x, y: hit.uv.y } : null;
  }

  /** The body's UV triangles (2D view guide). */
  uvTriangles(): { uv: Float32Array; index: Uint32Array | null }[] {
    return this.bodyMeshes.flatMap((m) => {
      const uv = m.geometry.getAttribute("uv");
      if (!uv) return [];
      const index = m.geometry.getIndex();
      const uvs = new Float32Array(uv.count * 2);
      for (let i = 0; i < uv.count; i++) {
        uvs[i * 2] = uv.getX(i);
        uvs[i * 2 + 1] = uv.getY(i);
      }
      return [{ uv: uvs, index: index ? Uint32Array.from(index.array) : null }];
    });
  }

  setCursor(cursor: string) {
    this.renderer.domElement.style.cursor = cursor;
  }

  private onDown(e: PointerEvent) {
    if (e.button !== 0) {
      this.down = null;
      return;
    }
    const uv = this.pick(e.clientX, e.clientY);
    const taken = this.handlers.onPointerDown({ uv, event: e });
    this.down = { x: e.clientX, y: e.clientY, taken, moved: false };
    if (taken) {
      this.controls.enabled = false;
      this.renderer.domElement.setPointerCapture(e.pointerId);
    }
  }

  private onMove(e: PointerEvent) {
    if (this.down && Math.hypot(e.clientX - this.down.x, e.clientY - this.down.y) > 4) this.down.moved = true;
    const dragging = Boolean(this.down?.taken);
    this.handlers.onPointerMove({ uv: this.pick(e.clientX, e.clientY), event: e }, dragging);
  }

  private onUp(e: PointerEvent) {
    const d = this.down;
    this.down = null;
    this.controls.enabled = true;
    if (!d) return;
    const info = { uv: this.pick(e.clientX, e.clientY), event: e };
    if (d.taken) this.handlers.onPointerUp(info);
    if (!d.moved && e.type === "pointerup") this.handlers.onClick(info);
  }

  private onWheel(e: WheelEvent) {
    if (!e.ctrlKey && !e.shiftKey && !e.altKey) return;
    const taken = this.handlers.onWheel(this.pick(e.clientX, e.clientY), e);
    if (taken || e.ctrlKey) {
      // Ctrl+wheel would also zoom the webview.
      e.preventDefault();
      e.stopImmediatePropagation();
    }
  }

  private resize() {
    const { clientWidth: w, clientHeight: h } = this.container;
    if (w === 0 || h === 0) return;
    this.renderer.setSize(w, h, false);
    this.camera.aspect = w / h;
    this.camera.updateProjectionMatrix();
    // Keep the car framed when the pane changes size, unless the user moved the camera.
    if (this.atHome) this.frameModel();
    this.requestRender();
  }

  requestRender() {
    if (this.frame || this.disposed) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      if (this.disposed) return;
      this.renderer.render(this.scene, this.camera);
    });
  }

  dispose() {
    this.disposed = true;
    cancelAnimationFrame(this.frame);
    this.resizeObserver.disconnect();
    for (const fn of this.cleanup) fn();
    this.controls.dispose();
    if (this.model) disposeObject(this.model, this.bodyMaterial);
    this.bodyMaterial.dispose();
    this.textures.art.dispose();
    this.textures.zones.dispose();
    this.textures.overlay.dispose();
    this.scene.environment?.dispose();
    this.renderer.dispose();
    this.renderer.domElement.remove();
  }
}

function disposeObject(root: THREE.Object3D, keep: THREE.Material) {
  root.traverse((o) => {
    if (!(o instanceof THREE.Mesh)) return;
    o.geometry.dispose();
    for (const mat of Array.isArray(o.material) ? o.material : [o.material]) {
      if (mat === keep) continue;
      for (const value of Object.values(mat)) {
        if (value instanceof THREE.Texture) value.dispose();
      }
      mat.dispose();
    }
  });
}
