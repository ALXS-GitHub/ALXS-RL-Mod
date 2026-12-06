import {
  Circle,
  Eye,
  EyeOff,
  GripVertical,
  ImageIcon,
  ImagePlus,
  Lock,
  Minus,
  PaintBucket,
  Square,
  Type,
  Unlock,
} from "lucide-react";
import { Reorder, useDragControls } from "motion/react";
import { useTranslation } from "react-i18next";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import type { ColorMode, Layer, ShapeKind } from "../model/doc";

interface LayersPanelProps {
  layers: readonly Layer[];
  selectedId: string | null;
  modes: readonly ColorMode[];
  team: string;
  accent: string;
  onSelect: (id: string) => void;
  onToggle: (id: string, key: "visible" | "locked") => void;
  /** Ids top → bottom while dragging; `done` when the drag ends. */
  onReorder: (idsTopDown: string[], done: boolean) => void;
  onAddImage: () => void;
  onAddText: () => void;
  onAddShape: (shape: ShapeKind) => void;
  onAddFill: () => void;
}

function LayerIcon({ layer }: { layer: Layer }) {
  const cls = "size-3.5 shrink-0 text-fg-subtle";
  switch (layer.kind) {
    case "image":
      return <ImageIcon className={cls} />;
    case "text":
      return <Type className={cls} />;
    case "fill":
      return <PaintBucket className={cls} />;
    case "shape":
      return layer.shape === "ellipse" ? (
        <Circle className={cls} />
      ) : layer.shape === "stripe" ? (
        <Minus className={cls} />
      ) : (
        <Square className={cls} />
      );
  }
}

function Row({
  layer,
  selected,
  swatch,
  onSelect,
  onToggle,
  onDragEnd,
}: {
  layer: Layer;
  selected: boolean;
  swatch: string;
  onSelect: () => void;
  onToggle: (key: "visible" | "locked") => void;
  onDragEnd: () => void;
}) {
  const { t } = useTranslation("editor");
  const controls = useDragControls();
  return (
    <Reorder.Item
      value={layer.id}
      dragListener={false}
      dragControls={controls}
      onDragEnd={onDragEnd}
      className="list-none"
    >
      <div
        role="button"
        tabIndex={0}
        aria-pressed={selected}
        onClick={onSelect}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            onSelect();
          }
        }}
        className={cn(
          "group flex h-8 items-center gap-1.5 rounded-[6px] border border-transparent pr-1 pl-0.5 text-[13px] outline-none transition-colors",
          selected
            ? "border-[color-mix(in_oklab,var(--color-accent)_55%,transparent)] bg-[color-mix(in_oklab,var(--color-accent)_10%,transparent)]"
            : "hover:bg-white/[0.04]",
          !layer.visible && "opacity-50",
        )}
      >
        <button
          type="button"
          tabIndex={-1}
          onPointerDown={(e) => {
            e.preventDefault();
            controls.start(e);
          }}
          onClick={(e) => e.stopPropagation()}
          aria-label={t("layers.drag")}
          className="grid h-full w-4 cursor-grab touch-none place-items-center text-fg-subtle/60 hover:text-fg-muted active:cursor-grabbing"
        >
          <GripVertical className="size-3.5" />
        </button>
        <LayerIcon layer={layer} />
        <span
          className="size-2.5 shrink-0 rounded-full shadow-[inset_0_0_0_1px_rgb(255_255_255/0.25)]"
          style={{ background: swatch }}
          title={t(`mode.${layer.mode}`)}
        />
        <span className="min-w-0 flex-1 truncate">{layer.name}</span>
        <button
          type="button"
          aria-label={layer.locked ? t("layers.unlock") : t("layers.lock")}
          onClick={(e) => {
            e.stopPropagation();
            onToggle("locked");
          }}
          className={cn(
            "grid size-6 place-items-center rounded-[5px] text-fg-subtle hover:bg-white/[0.07] hover:text-fg",
            !layer.locked && "opacity-0 group-hover:opacity-100 focus-visible:opacity-100",
          )}
        >
          {layer.locked ? <Lock className="size-3.5" /> : <Unlock className="size-3.5" />}
        </button>
        <button
          type="button"
          aria-label={layer.visible ? t("layers.hide") : t("layers.show")}
          onClick={(e) => {
            e.stopPropagation();
            onToggle("visible");
          }}
          className="grid size-6 place-items-center rounded-[5px] text-fg-subtle hover:bg-white/[0.07] hover:text-fg"
        >
          {layer.visible ? <Eye className="size-3.5" /> : <EyeOff className="size-3.5" />}
        </button>
      </div>
    </Reorder.Item>
  );
}

/** Layer list (top layer first), drag to reorder, and the add buttons. */
export function LayersPanel({
  layers,
  selectedId,
  modes,
  team,
  accent,
  onSelect,
  onToggle,
  onReorder,
  onAddImage,
  onAddText,
  onAddShape,
  onAddFill,
}: LayersPanelProps) {
  const { t } = useTranslation("editor");
  const topDown = [...layers].reverse();
  const ids = topDown.map((l) => l.id);
  const swatch = (l: Layer) => (l.mode === "team" ? team : l.mode === "accent" ? accent : l.color);

  const add: { key: string; icon: typeof ImagePlus; label: string; run: () => void }[] = [
    { key: "image", icon: ImagePlus, label: t("add.image"), run: onAddImage },
    { key: "text", icon: Type, label: t("add.text"), run: onAddText },
    { key: "rect", icon: Square, label: t("add.rect"), run: () => onAddShape("rect") },
    { key: "ellipse", icon: Circle, label: t("add.ellipse"), run: () => onAddShape("ellipse") },
    { key: "stripe", icon: Minus, label: t("add.stripe"), run: () => onAddShape("stripe") },
    { key: "fill", icon: PaintBucket, label: t("add.fill"), run: onAddFill },
  ];

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex items-center justify-between gap-2 px-3 pt-3 pb-2">
        <h2 className="text-[13px] font-semibold">{t("layers.title")}</h2>
        <span className="text-xs text-fg-subtle tabular-nums">{layers.length}</span>
      </div>
      <div className="grid grid-cols-6 gap-1 px-3 pb-2">
        {add.map((a) => (
          <Tooltip key={a.key} content={a.label}>
            <button
              type="button"
              aria-label={a.label}
              onClick={a.run}
              className="grid h-8 place-items-center rounded-[6px] border border-line bg-white/[0.03] text-fg-muted transition-colors hover:border-line-strong hover:bg-white/[0.07] hover:text-fg [&_svg]:size-4"
            >
              <a.icon />
            </button>
          </Tooltip>
        ))}
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
        {layers.length === 0 ? (
          <p className="px-2 py-6 text-center text-xs text-fg-subtle">{t("layers.empty")}</p>
        ) : (
          <Reorder.Group
            axis="y"
            values={ids}
            onReorder={(next: string[]) => onReorder(next, false)}
            className="flex flex-col gap-0.5"
          >
            {topDown.map((layer) => (
              <Row
                key={layer.id}
                layer={layer}
                selected={layer.id === selectedId}
                swatch={swatch(layer)}
                onSelect={() => onSelect(layer.id)}
                onToggle={(key) => onToggle(layer.id, key)}
                onDragEnd={() => onReorder(ids, true)}
              />
            ))}
          </Reorder.Group>
        )}
      </div>
      {modes.length > 1 ? (
        <p className="border-line border-t px-3 py-2 text-[11px] leading-relaxed text-fg-subtle">
          {t("layers.modesHint")}
        </p>
      ) : null}
    </div>
  );
}
