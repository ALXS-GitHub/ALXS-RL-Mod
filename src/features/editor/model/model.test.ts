import { describe, expect, it } from "vitest";
import {
  duplicateLayer,
  editorDocSchema,
  fitImage,
  insertLayer,
  makeFillLayer,
  makeImageLayer,
  makeShapeLayer,
  modesFor,
  moveLayer,
  newDoc,
  parseDoc,
  referencedAssets,
  removeLayer,
  reorderTopDown,
} from "./doc";
import { canRedo, canUndo, historyReducer, initHistory } from "./history";
import { artColor, gameColor, luminance, ZONE_COLOR } from "./zones";

describe("document", () => {
  it("imports images in their own colours (fixed)", () => {
    expect(makeImageLayer("logo", "logo.png", { w: 0.2, h: 0.2 }).mode).toBe("fixed");
  });

  it("starts with the team colour as base coat on cars, a fixed colour on the ball", () => {
    expect(newDoc("decal", 23).base.mode).toBe("team");
    const ball = newDoc("ball", 23);
    expect(ball.base.mode).toBe("fixed");
    expect(ball.bodyId).toBeNull();
    expect(modesFor("ball")).toEqual(["fixed"]);
    expect(modesFor("decal")).toEqual(["team", "accent", "fixed"]);
  });

  it("round-trips through the schema and rejects garbage", () => {
    const doc = insertLayer(newDoc("decal", 23), makeShapeLayer("s", "rect", "accent", "#ffffff"));
    const json = JSON.parse(JSON.stringify(doc));
    expect(parseDoc(json)).toEqual(doc);
    expect(parseDoc({ version: 99 })).toBeNull();
    expect(parseDoc({ ...json, layers: [{ kind: "image" }] })).toBeNull();
    // Defaults fill missing optional fields of older documents.
    const minimal = editorDocSchema.parse({
      version: 1,
      kind: "ball",
      bodyId: null,
      base: { mode: "fixed", color: "#000000" },
      layers: [{ id: "a", name: "fill", kind: "fill" }],
    });
    expect(minimal.layers[0]).toMatchObject({ visible: true, locked: false, opacity: 1, mode: "fixed" });
    expect(minimal.pack).toBeNull();
  });

  it("orders, moves, removes and duplicates layers", () => {
    const a = makeFillLayer("a", "fixed", "#111111");
    const b = makeShapeLayer("b", "rect", "team", "#ffffff");
    const c = makeShapeLayer("c", "ellipse", "team", "#ffffff");
    let doc = insertLayer(insertLayer(insertLayer(newDoc("decal", 23), a), b), c);
    expect(doc.layers.map((l) => l.name)).toEqual(["a", "b", "c"]);
    // Inserted just above the given layer.
    const d = makeShapeLayer("d", "stripe", "team", "#ffffff");
    doc = insertLayer(doc, d, a.id);
    expect(doc.layers.map((l) => l.name)).toEqual(["a", "d", "b", "c"]);
    doc = moveLayer(doc, a.id, 2);
    expect(doc.layers.map((l) => l.name)).toEqual(["d", "b", "a", "c"]);
    expect(moveLayer(doc, c.id, 5)).toBe(doc);
    doc = reorderTopDown(doc, [d.id, c.id, b.id, a.id]);
    expect(doc.layers.map((l) => l.name)).toEqual(["a", "b", "c", "d"]);
    expect(reorderTopDown(doc, [a.id])).toBe(doc);
    doc = removeLayer(doc, b.id);
    expect(doc.layers).toHaveLength(3);
    const copy = duplicateLayer(c, "c copy");
    expect(copy.id).not.toBe(c.id);
    if (copy.kind === "shape") expect(copy.transform.x).toBeGreaterThan(c.transform.x);
  });

  it("fits images keeping their pixel aspect on non-square textures", () => {
    const wide = fitImage(400, 200, 2048, 1024, 0.5);
    // 1024 px × 512 px on a 2048 × 1024 texture.
    expect(wide.w).toBeCloseTo(0.5);
    expect(wide.h).toBeCloseTo(0.5);
    const tall = fitImage(100, 400, 1000, 1000, 0.4);
    expect(tall.h).toBeCloseTo(0.4);
    expect(tall.w).toBeCloseTo(0.1);
  });

  it("lists the images a document uses once", () => {
    const img = makeImageLayer("i", "abc.png", { w: 0.1, h: 0.1 });
    const doc = insertLayer(insertLayer(newDoc("ball", null), img), { ...img, id: "other" });
    expect(referencedAssets(doc)).toEqual(["abc.png"]);
  });
});

describe("history", () => {
  it("records steps, undoes and redoes", () => {
    let h = initHistory(0);
    h = historyReducer(h, { type: "set", value: 1 });
    h = historyReducer(h, { type: "set", value: 2 });
    expect(canUndo(h)).toBe(true);
    h = historyReducer(h, { type: "undo" });
    expect(h.present).toBe(1);
    expect(canRedo(h)).toBe(true);
    h = historyReducer(h, { type: "redo" });
    expect(h.present).toBe(2);
    h = historyReducer(h, { type: "undo" });
    h = historyReducer(h, { type: "set", value: 5 });
    expect(canRedo(h)).toBe(false);
  });

  it("coalesces a gesture into one step", () => {
    let h = initHistory(0);
    for (const v of [1, 2, 3]) h = historyReducer(h, { type: "set", value: v, transient: true });
    expect(h.present).toBe(3);
    expect(h.past).toEqual([]);
    h = historyReducer(h, { type: "commit" });
    expect(h.past).toEqual([0]);
    h = historyReducer(h, { type: "undo" });
    expect(h.present).toBe(0);
  });

  it("undo during a gesture reverts the whole gesture", () => {
    let h = initHistory("a");
    h = historyReducer(h, { type: "set", value: "b", transient: true });
    h = historyReducer(h, { type: "update", fn: (s) => `${s}c`, transient: true });
    expect(h.present).toBe("bc");
    h = historyReducer(h, { type: "undo" });
    expect(h.present).toBe("a");
    expect(h.future).toEqual(["bc"]);
  });

  it("is bounded", () => {
    let h = initHistory(0);
    for (let i = 1; i <= 150; i++) h = historyReducer(h, { type: "set", value: i });
    expect(h.past.length).toBe(100);
    expect(historyReducer(h, { type: "reset", value: 7 })).toEqual(initHistory(7));
  });
});

describe("zones", () => {
  const blue: [number, number, number] = [0, 0.2, 1];
  const white: [number, number, number] = [1, 1, 1];

  it("maps colour modes to mask channels", () => {
    expect(ZONE_COLOR).toEqual({ team: "#ff0000", accent: "#00ff00", fixed: "#000000" });
    expect(artColor("team", "#123456")).toBe("#ffffff");
    expect(artColor("fixed", "#123456")).toBe("#123456");
  });

  it("paints team zones with the colour over the art's luminance", () => {
    const painted = gameColor(white, [1, 0, 0], blue, white);
    painted.forEach((c, i) => {
      expect(c).toBeCloseTo(blue[i] ?? -1);
    });
    const grey: [number, number, number] = [0.5, 0.5, 0.5];
    const out = gameColor(grey, [1, 0, 0], blue, white);
    expect(out[2]).toBeCloseTo(0.5);
    expect(luminance(grey)).toBeCloseTo(0.5);
  });

  it("keeps the art where the mask is black and blends partial coverage", () => {
    const art: [number, number, number] = [0.9, 0.1, 0.1];
    expect(gameColor(art, [0, 0, 0], blue, white)).toEqual(art);
    const accent: [number, number, number] = [0, 1, 0];
    const half = gameColor(white, [0, 0.5, 0], blue, accent);
    expect(half[0]).toBeCloseTo(0.5);
    expect(half[1]).toBeCloseTo(1);
  });
});
