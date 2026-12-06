import { invoke } from "@tauri-apps/api/core";
import { z } from "zod";
import { ballPackSchema } from "@/features/ball/api";
import { decalPackSchema, targetSlotSchema } from "@/features/decals/api";
import { toAppError } from "@/lib/errors";
import { call, callVoid } from "@/lib/ipc";

// Mirrors src-tauri/src/editor/{targets,projects,export,commands}.rs and the
// `models_get` contract of src-tauri/src/models/.

export const editorBodySchema = z.object({
  bodyId: z.number().int(),
  bodyName: z.string(),
  bodyFolder: z.string(),
  modelTarget: z.string(),
  hybrid: z.boolean(),
  slots: z.array(targetSlotSchema),
});
export type EditorBody = z.infer<typeof editorBodySchema>;

export const editorTargetsSchema = z.object({
  bodies: z.array(editorBodySchema),
  ball: z.object({ modelTarget: z.string(), texture: z.string(), ballFolder: z.string() }),
});
export type EditorTargets = z.infer<typeof editorTargetsSchema>;

export const projectKindSchema = z.enum(["decal", "ball"]);

export const projectSummarySchema = z.object({
  id: z.string(),
  name: z.string(),
  kind: projectKindSchema,
  bodyId: z.number().int().nullable(),
  updatedAt: z.string(),
  previewPath: z.string().nullable(),
});
export type ProjectSummary = z.infer<typeof projectSummarySchema>;

export const projectAssetSchema = z.object({ fileName: z.string(), path: z.string() });
export type ProjectAsset = z.infer<typeof projectAssetSchema>;

export const projectDataSchema = z.object({
  id: z.string(),
  name: z.string(),
  kind: projectKindSchema,
  bodyId: z.number().int().nullable(),
  updatedAt: z.string(),
  /** Layer document, validated by `parseDoc` (model/doc.ts). */
  doc: z.unknown(),
  assets: z.array(projectAssetSchema),
});
export type ProjectData = z.infer<typeof projectDataSchema>;

export const renderInfoSchema = z.object({ path: z.string(), width: z.number(), height: z.number() });

export const exportedPackSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("decal"), pack: decalPackSchema }),
  z.object({ kind: z.literal("ball"), pack: ballPackSchema }),
]);
export type ExportedPack = z.infer<typeof exportedPackSchema>;

export interface ProjectInput {
  id: string;
  name: string;
  kind: "decal" | "ball";
  bodyId: number | null;
  doc: unknown;
}

export type RenderRole = "art" | "zones" | "ball" | "thumb";

// ── 3D models (backend: src-tauri/src/models/, another slice) ─────────

export const modelInfoSchema = z.object({
  target: z.string(),
  /** Absolute GLB path under %LOCALAPPDATA%\ALXS-RL-Mod\models\. */
  glbPath: z.string(),
  skinSize: z.object({ width: z.number().int().positive(), height: z.number().int().positive() }),
  /** PNG in skin UV space, shown as the background guide. */
  templatePath: z.string().nullable(),
  build: z.string(),
});
export type ModelInfo = z.infer<typeof modelInfoSchema>;

export const editorApi = {
  targets: () => call("editor_targets", {}, editorTargetsSchema),
  projects: () => call("editor_projects_list", {}, z.array(projectSummarySchema)),
  load: (id: string) => call("editor_project_load", { id }, projectDataSchema),
  save: (project: ProjectInput) => call("editor_project_save", { project }, projectSummarySchema),
  remove: (id: string) => callVoid("editor_project_delete", { id }),
  importImage: (projectId: string, path: string) =>
    call("editor_import_image", { projectId, path }, projectAssetSchema),
  /** PNG bytes as a raw IPC body (no base64 round trip). */
  saveRender: async (projectId: string, role: RenderRole, png: Uint8Array) => {
    let raw: unknown;
    try {
      raw = await invoke("editor_save_render", png, {
        headers: { "x-project-id": projectId, "x-render-role": role },
      });
    } catch (err) {
      throw toAppError(err);
    }
    return renderInfoSchema.parse(raw);
  },
  export: (req: { projectId: string; name: string; overwrite: boolean }) =>
    call("editor_export", { req }, exportedPackSchema),
  model: (target: string) => call("models_get", { target }, modelInfoSchema),
};
