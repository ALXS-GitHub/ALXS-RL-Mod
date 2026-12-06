import type { ColorMode } from "./doc";

/**
 * Hybrid decal convention (`src-tauri/src/decals/convert.rs`, stock
 * `Body_Paintable_Diffuse_Mat`): the art (`1_Diffuse_Skin`) holds literal
 * colours; the zone mask (`2_Diffuse_Skin_Mask`) marks R = team (primary)
 * colour, G = accent colour, black = the art as is. Under a zone the game
 * shows the desaturated art × the chosen colour.
 */

export type Rgb = readonly [number, number, number];

/** Zone mask colour of a layer drawn in `mode`. */
export const ZONE_COLOR: Record<ColorMode, string> = {
  team: "#ff0000",
  accent: "#00ff00",
  fixed: "#000000",
};

/**
 * Art colour of a flat layer (shape, text, fill): painted zones take the
 * art's luminance as shading, so they are drawn white (the colour shows as
 * picked, as `decals::convert` does for AlphaConsole zones).
 */
export function artColor(mode: ColorMode, color: string): string {
  return mode === "fixed" ? color : "#ffffff";
}

/** Rec. 709 luminance, the weights the preview shader uses. */
export function luminance([r, g, b]: Rgb): number {
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

const mix = (a: number, b: number, t: number) => a + (b - a) * t;

/**
 * Colour the game shows for one texel (channels 0..1, linear): the
 * reference of `ZONE_SHADER` (tested; keep both in sync).
 */
export function gameColor(art: Rgb, zone: Rgb, team: Rgb, accent: Rgb): Rgb {
  const lum = luminance(art);
  const step = (c: Rgb, tint: Rgb, t: number): Rgb => [
    mix(c[0], lum * tint[0], t),
    mix(c[1], lum * tint[1], t),
    mix(c[2], lum * tint[2], t),
  ];
  return step(step(art, team, zone[0]), accent, zone[1]);
}

/** GLSL of [`gameColor`], spliced into the body material (three.js `map_fragment`). */
export const ZONE_SHADER = /* glsl */ `
#ifdef USE_MAP
  vec4 artTexel = texture2D( map, vMapUv );
  vec4 zoneTexel = texture2D( zonesMap, vMapUv );
  float artLum = dot( artTexel.rgb, vec3( 0.2126, 0.7152, 0.0722 ) );
  vec3 painted = mix( artTexel.rgb, artLum * teamColor, zoneTexel.r );
  painted = mix( painted, artLum * accentColor, zoneTexel.g );
  vec4 overlayTexel = texture2D( overlayMap, vMapUv );
  painted = mix( painted, overlayTexel.rgb, overlayTexel.a );
  diffuseColor.rgb *= painted;
#endif
`;

/** Default preview colours (the in-game defaults are close to these). */
export const TEAM_PREVIEW = {
  blue: "#1f6dff",
  orange: "#ff7a1a",
} as const;
export const ACCENT_PREVIEW = "#e8e8e8";
