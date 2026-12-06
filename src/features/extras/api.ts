import { z } from "zod";
import { call } from "@/lib/ipc";

// Mirrors src-tauri/src/extras/bakkes.rs (replays: features/replays)

export const bakkesStatusSchema = z.object({
  installed: z.boolean(),
  dataDir: z.string().nullable(),
  injectorPath: z.string().nullable(),
  plugins: z.array(z.object({ name: z.string(), sizeBytes: z.number() })),
  alphaConsoleData: z.boolean(),
  workshopDir: z.string().nullable(),
});
export type BakkesStatus = z.infer<typeof bakkesStatusSchema>;

export const extrasApi = {
  bakkes: () => call("bakkesmod_status", {}, bakkesStatusSchema),
};
