import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { notify } from "@/components/ui/toast";
import { editorApi } from "./api";

export const editorKeys = {
  targets: ["editor", "targets"] as const,
  projects: ["editor", "projects"] as const,
  model: (target: string) => ["editor", "model", target] as const,
};

export function useEditorTargets() {
  return useQuery({ queryKey: editorKeys.targets, queryFn: editorApi.targets, staleTime: Infinity });
}

export function useEditorProjects() {
  return useQuery({ queryKey: editorKeys.projects, queryFn: editorApi.projects, staleTime: 10_000 });
}

/**
 * 3D model of a body or the ball. Fails while the models backend is
 * missing or cannot extract the model: the editor then works in 2D (cars)
 * or on a sphere (ball). No retry: the failure is a state, not a glitch.
 */
export function useModel(target: string | null) {
  return useQuery({
    queryKey: editorKeys.model(target ?? ""),
    queryFn: () => editorApi.model(target ?? ""),
    enabled: Boolean(target),
    staleTime: Infinity,
    retry: false,
  });
}

export function useDeleteProject() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => editorApi.remove(id),
    onSettled: () => void qc.invalidateQueries({ queryKey: editorKeys.projects }),
    onError: notify.error,
  });
}
