import { create } from "zustand";
import { persist } from "zustand/middleware";

/** Which side panels of the editor are shown (kept between sessions). */
interface EditorLayout {
  showLayers: boolean;
  showInspector: boolean;
  toggleLayers: () => void;
  toggleInspector: () => void;
  /** Hides both panels, or shows both when they are already hidden. */
  togglePanels: () => void;
}

export const useEditorLayout = create<EditorLayout>()(
  persist(
    (set) => ({
      showLayers: true,
      showInspector: true,
      toggleLayers: () => set((s) => ({ showLayers: !s.showLayers })),
      toggleInspector: () => set((s) => ({ showInspector: !s.showInspector })),
      togglePanels: () =>
        set((s) => {
          const show = !(s.showLayers || s.showInspector);
          return { showLayers: show, showInspector: show };
        }),
    }),
    { name: "alxs-editor-layout" },
  ),
);

/** CSS grid columns of the workspace for the visible panels. */
export function workspaceColumns(showLayers: boolean, showInspector: boolean): string {
  return [showLayers ? "248px" : null, "minmax(0,1fr)", showInspector ? "268px" : null]
    .filter(Boolean)
    .join(" ");
}
