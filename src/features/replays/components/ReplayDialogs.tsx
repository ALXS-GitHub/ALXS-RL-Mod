import { Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { notify } from "@/components/ui/toast";
import type { ReplayEntry } from "../api";
import { replayTitle } from "../lib";
import { useDeleteReplays, useRenameReplay } from "../queries";

/** Mirrors `replays::rename::MAX_NAME_CHARS`. */
const MAX_NAME = 64;

export function RenameDialog({ replay, onClose }: { replay: ReplayEntry | null; onClose: () => void }) {
  const { t } = useTranslation("replays");
  const { t: tc } = useTranslation();
  const rename = useRenameReplay();
  const [name, setName] = useState("");

  useEffect(() => {
    if (replay) setName(replayTitle(replay) ?? "");
  }, [replay]);

  const trimmed = name.trim();
  const save = () => {
    if (!replay || !trimmed) return;
    rename.mutate(
      { path: replay.path, name: trimmed },
      {
        onSuccess: () => {
          notify.success(t("rename.done"));
          onClose();
        },
      },
    );
  };

  return (
    <Dialog open={replay !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogContent
        size="sm"
        title={t("rename.title")}
        description={t("rename.description")}
        footer={
          <>
            <Button variant="ghost" onClick={onClose}>
              {tc("actions.cancel")}
            </Button>
            <Button
              variant="primary"
              onClick={save}
              loading={rename.isPending}
              disabled={!trimmed || (replay !== null && trimmed === replayTitle(replay))}
            >
              {tc("actions.rename")}
            </Button>
          </>
        }
      >
        <form
          onSubmit={(e) => {
            e.preventDefault();
            save();
          }}
        >
          <label className="flex flex-col gap-1.5 text-sm">
            <span className="text-fg-muted">{t("rename.label")}</span>
            <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={MAX_NAME} autoFocus />
          </label>
        </form>
      </DialogContent>
    </Dialog>
  );
}

export function DeleteDialog({
  replay,
  onClose,
  onDeleted,
}: {
  replay: ReplayEntry | null;
  onClose: () => void;
  onDeleted?: () => void;
}) {
  const { t } = useTranslation("replays");
  const { t: tc } = useTranslation();
  const del = useDeleteReplays();

  const confirm = () => {
    if (!replay) return;
    del.mutate([replay.path], {
      onSuccess: () => {
        notify.success(t("delete.done"));
        onDeleted?.();
        onClose();
      },
    });
  };

  return (
    <Dialog open={replay !== null} onOpenChange={(open) => !open && onClose()}>
      <DialogContent
        size="sm"
        title={t("delete.title")}
        description={t("delete.description", {
          name: (replay && replayTitle(replay)) ?? replay?.fileName ?? "",
        })}
        footer={
          <>
            <Button variant="ghost" onClick={onClose}>
              {tc("actions.cancel")}
            </Button>
            <Button variant="danger" onClick={confirm} loading={del.isPending}>
              <Trash2 />
              {t("delete.confirm")}
            </Button>
          </>
        }
      />
    </Dialog>
  );
}
