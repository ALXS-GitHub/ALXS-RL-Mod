import { describe, expect, it } from "vitest";
import { pickPreview } from "./MapArt";

describe("pickPreview", () => {
  it("a single source", () => {
    expect(pickPreview("a.jpg", new Set())).toBe("a.jpg");
    expect(pickPreview(null, new Set())).toBeNull();
  });

  it("falls back to the next candidate when the local file failed", () => {
    const sources = ["http://asset.localhost/preview.jpg", "https://cdn.bakkesplugins.com/b.jpg"];
    expect(pickPreview(sources, new Set())).toBe(sources[0]);
    expect(pickPreview(sources, new Set([sources[0] as string]))).toBe(sources[1]);
  });

  it("skips missing candidates and gives up when all failed", () => {
    expect(pickPreview([null, "b.jpg"], new Set())).toBe("b.jpg");
    expect(pickPreview(["a.jpg", null], new Set(["a.jpg"]))).toBeNull();
  });
});
