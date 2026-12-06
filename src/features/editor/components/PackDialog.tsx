import { AlertTriangle, Library, Sparkles } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Segmented } from "@/components/ui/segmented";
import { Select } from "@/components/ui/select";
import type { TargetSlot } from "@/features/decals/api";

export type PackMode = "save" | "apply";

interface PackDialogProps {
  open: boolean;
  mode: PackMode;
  kind: "decal" | "ball";
  defaultName: string;
  slots: readonly TargetSlot[];
  defaultSlot: string | null;
  /** Why applying is not possible right now (game running, keys…). */
  blocked: string | null;
  busy: boolean;
  /** A pack of that name made in the editor exists: offer to replace it. */
  conflict: boolean;
  onConfirm: (name: string, slot: string | null, overwrite: boolean) => void;
  onClose: () => void;
}

/** "Save as pack" and "Apply": pack name (+ decal slot when applying). */
export function PackDialog({
  open,
  mode,
  kind,
  defaultName,
  slots,
  defaultSlot,
  blocked,
  busy,
  conflict,
  onConfirm,
  onClose,
}: PackDialogProps) {
  const { t } = useTranslation("editor");
  const [name, setName] = useState(defaultName);
  const [slot, setSlot] = useState<string | null>(defaultSlot ?? slots[0]?.key ?? null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: reset when the dialog opens
  useEffect(() => {
    if (!open) return;
    setName(defaultName);
    setSlot(defaultSlot && slots.some((s) => s.key === defaultSlot) ? defaultSlot : (slots[0]?.key ?? null));
  }, [open]);

  const applying = mode === "apply";
  const disabled = !name.trim() || (applying && (Boolean(blocked) || (kind === "decal" && !slot)));
  const submit = (overwrite: boolean) => {
    if (!disabled) onConfirm(name.trim(), kind === "decal" ? slot : null, overwrite);
  };

  return (
    <Dialog open={open} onOpenChange={(o) => !o && !busy && onClose()}>
      <DialogContent
        size="sm"
        title={applying ? t("pack.applyTitle") : t("pack.saveTitle")}
        description={applying ? t(`pack.applyHint.${kind}`) : t(`pack.saveHint.${kind}`)}
        footer={
          <>
            <Button variant="ghost" onClick={onClose} disabled={busy}>
              {t("pack.cancel")}
            </Button>
            {conflict ? (
              <Button variant="danger" loading={busy} disabled={disabled} onClick={() => submit(true)}>
                {t("pack.replace")}
              </Button>
            ) : (
              <Button variant="primary" loading={busy} disabled={disabled} onClick={() => submit(false)}>
                {applying ? <Sparkles /> : <Library />}
                {applying ? t("pack.apply") : t("pack.save")}
              </Button>
            )}
          </>
        }
      >
        <form
          className="flex flex-col gap-4"
          onSubmit={(e) => {
            e.preventDefault();
            submit(conflict);
          }}
        >
          <label className="flex flex-col gap-1.5">
            <span className="text-xs text-fg-subtle">{t("pack.name")}</span>
            <Input value={name} onChange={(e) => setName(e.target.value)} maxLength={64} autoFocus />
          </label>
          {applying && kind === "decal" && slots.length > 0 ? (
            <div className="flex flex-col gap-1.5">
              <span className="text-xs text-fg-subtle">{t("pack.slot")}</span>
              {slots.length > 3 ? (
                <Select
                  value={slot ?? undefined}
                  onValueChange={setSlot}
                  options={slots.map((s) => ({ value: s.key, label: s.label }))}
                />
              ) : (
                <Segmented
                  value={slot ?? ""}
                  onValueChange={setSlot}
                  options={slots.map((s) => ({ value: s.key, label: s.label }))}
                />
              )}
              <p className="text-[11px] text-fg-subtle">{t("pack.slotHint")}</p>
            </div>
          ) : null}
          {conflict ? (
            <p className="flex items-start gap-2 text-xs text-warning">
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
              {t("pack.conflict", { name: name.trim() })}
            </p>
          ) : null}
          {applying && blocked ? (
            <p className="flex items-start gap-2 text-xs text-warning">
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
              {blocked}
            </p>
          ) : null}
        </form>
      </DialogContent>
    </Dialog>
  );
}
