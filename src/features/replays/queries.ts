import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { notify } from "@/components/ui/toast";
import { type MetaPatch, type ReplayEntry, type ReplayList, replaysApi } from "./api";

export const replaysKeys = {
  list: ["replays", "list"] as const,
  stats: (path: string) => ["replays", "stats", path] as const,
};

export function useReplayList() {
  return useQuery({ queryKey: replaysKeys.list, queryFn: replaysApi.list, staleTime: 60_000 });
}

/** Heavy (network stream decode) but cached on disk: never refetched in a session. */
export function useReplayStats(path: string | null, enabled = true) {
  return useQuery({
    queryKey: replaysKeys.stats(path ?? ""),
    queryFn: () => replaysApi.stats(path ?? ""),
    enabled: enabled && path !== null,
    staleTime: Number.POSITIVE_INFINITY,
    retry: false,
  });
}

function patchEntry(list: ReplayList | undefined, path: string, f: (r: ReplayEntry) => ReplayEntry) {
  if (!list) return list;
  return { ...list, replays: list.replays.map((r) => (r.path === path ? f(r) : r)) };
}

export function useRenameReplay() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ path, name }: { path: string; name: string }) => replaysApi.rename(path, name),
    onSuccess: (entry) => {
      qc.setQueryData<ReplayList>(replaysKeys.list, (list) => patchEntry(list, entry.path, () => entry));
    },
    onError: notify.error,
  });
}

export function useDeleteReplays() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (paths: string[]) => replaysApi.delete(paths),
    onSuccess: (_n, paths) => {
      const gone = new Set(paths);
      qc.setQueryData<ReplayList>(replaysKeys.list, (list) =>
        list ? { ...list, replays: list.replays.filter((r) => !gone.has(r.path)) } : list,
      );
    },
    onError: notify.error,
  });
}

export function useUpdateMeta() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ entry, patch }: { entry: ReplayEntry; patch: MetaPatch }) =>
      replaysApi.updateMeta(entry.summary?.id ?? entry.fileName.replace(/\.replay$/i, ""), patch),
    // Optimistic: stars and tags react instantly.
    onMutate: ({ entry, patch }) => {
      qc.setQueryData<ReplayList>(replaysKeys.list, (list) =>
        patchEntry(list, entry.path, (r) => ({ ...r, meta: { ...r.meta, ...patch } })),
      );
    },
    onSuccess: (meta, { entry }) => {
      qc.setQueryData<ReplayList>(replaysKeys.list, (list) =>
        patchEntry(list, entry.path, (r) => ({ ...r, meta })),
      );
    },
    onError: (err) => {
      notify.error(err);
      void qc.invalidateQueries({ queryKey: replaysKeys.list });
    },
  });
}
