import {
  AlignCenter,
  ArrowDown,
  ArrowUp,
  Copy,
  FlipHorizontal2,
  FlipVertical2,
  Italic,
  Maximize2,
  Trash2,
} from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { ColorSwatchButton } from "@/components/ui/color-picker";
import { Kbd } from "@/components/ui/feedback";
import { Input } from "@/components/ui/input";
import { Segmented } from "@/components/ui/segmented";
import { Select } from "@/components/ui/select";
import { Slider } from "@/components/ui/slider";
import { Tooltip } from "@/components/ui/tooltip";
import { cn } from "@/lib/cn";
import {
  type BaseCoat,
  type ColorMode,
  FONT_FAMILIES,
  hasTransform,
  type Layer,
  type ShapeKind,
  shapeKinds,
  type Transform,
} from "../model/doc";
import { normalizeAngle } from "../model/geometry";

export interface InspectorActions {
  /** `transient`: part of a gesture (slider drag, typing), committed by `commit`. */
  update: (id: string, patch: (layer: Layer) => Layer, transient?: boolean) => void;
  commit: () => void;
  /** Commits shortly after the last transient change (colour picker, wheel). */
  commitSoon: () => void;
  duplicate: (id: string) => void;
  remove: (id: string) => void;
  move: (id: string, delta: number) => void;
  setBase: (base: BaseCoat, transient?: boolean) => void;
}

function Group({ title, children }: { title?: ReactNode; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-2.5 border-line border-b px-3 py-3 last:border-b-0">
      {title ? <p className="text-xs font-medium text-fg-subtle">{title}</p> : null}
      {children}
    </div>
  );
}

function Row({ label, children }: { label: ReactNode; children: ReactNode }) {
  return (
    <div className="flex min-h-7 items-center justify-between gap-3">
      <span className="text-xs text-fg-muted">{label}</span>
      <div className="flex min-w-0 items-center gap-1.5">{children}</div>
    </div>
  );
}

/** Numeric field: live while typing (transient), committed on blur/Enter. */
function NumberField({
  value,
  onChange,
  onCommit,
  suffix,
  step = 1,
  label,
}: {
  value: number;
  onChange: (v: number) => void;
  onCommit: () => void;
  suffix?: string;
  step?: number;
  label: string;
}) {
  const [draft, setDraft] = useState(String(value));
  useEffect(() => setDraft(String(value)), [value]);
  return (
    <label className="relative flex items-center">
      <span className="sr-only">{label}</span>
      <Input
        type="number"
        step={step}
        value={draft}
        onChange={(e) => {
          setDraft(e.target.value);
          const v = Number.parseFloat(e.target.value);
          if (Number.isFinite(v)) onChange(v);
        }}
        onBlur={() => {
          setDraft(String(value));
          onCommit();
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") (e.target as HTMLInputElement).blur();
        }}
        className="h-7 w-[74px] pr-6 text-right text-xs tabular-nums"
      />
      {suffix ? (
        <span className="pointer-events-none absolute right-2 text-[11px] text-fg-subtle">{suffix}</span>
      ) : null}
    </label>
  );
}

const pct = (v: number) => Math.round(v * 1000) / 10;

function ModeControl({
  modes,
  mode,
  color,
  showColor,
  onMode,
  onColor,
}: {
  modes: readonly ColorMode[];
  mode: ColorMode;
  color: string;
  showColor: boolean;
  onMode: (m: ColorMode) => void;
  onColor: (hex: string) => void;
}) {
  const { t } = useTranslation("editor");
  return (
    <>
      {modes.length > 1 ? (
        <>
          <Segmented
            size="sm"
            value={mode}
            onValueChange={onMode}
            options={modes.map((m) => ({ value: m, label: t(`mode.${m}`) }))}
            className="w-full [&>button]:flex-1 [&>button]:justify-center"
            aria-label={t("inspector.colorMode")}
          />
          <p className="text-[11px] leading-relaxed text-fg-subtle">{t(`mode.${mode}Hint`)}</p>
        </>
      ) : null}
      {showColor && mode === "fixed" ? (
        <Row label={t("inspector.color")}>
          <span className="font-mono text-[11px] text-fg-subtle uppercase">{color}</span>
          <ColorSwatchButton
            value={color}
            onChange={onColor}
            label={t("inspector.color")}
            className="size-6"
          />
        </Row>
      ) : null}
    </>
  );
}

function BaseCoatGroup({
  base,
  modes,
  actions,
}: {
  base: BaseCoat;
  modes: readonly ColorMode[];
  actions: InspectorActions;
}) {
  const { t } = useTranslation("editor");
  return (
    <Group title={t("base.title")}>
      <ModeControl
        modes={modes}
        mode={base.mode}
        color={base.color}
        showColor
        onMode={(mode) => actions.setBase({ ...base, mode })}
        onColor={(color) => {
          actions.setBase({ ...base, color }, true);
          actions.commitSoon();
        }}
      />
    </Group>
  );
}

interface InspectorProps {
  layer: Layer | null;
  base: BaseCoat;
  modes: readonly ColorMode[];
  /** Texture aspect (width / height): keeps "fit width" square in pixels. */
  aspect: number;
  actions: InspectorActions;
}

/** Properties of the selected layer, or the base coat and shortcuts. */
export function Inspector({ layer, base, modes, aspect, actions }: InspectorProps) {
  const { t } = useTranslation("editor");

  if (!layer) {
    return (
      <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
        <BaseCoatGroup base={base} modes={modes} actions={actions} />
        <Group title={t("shortcuts.title")}>
          <ul className="flex flex-col gap-1.5 text-[11px] text-fg-muted">
            {(
              [
                ["Ctrl Z", "undo"],
                ["Ctrl Y", "redo"],
                ["Ctrl D", "duplicate"],
                ["Del", "delete"],
                ["←↑→↓", "nudge"],
                ["Ctrl ⟳", "scale"],
                ["Shift ⟳", "rotate"],
                ["Shift", "constrain"],
                ["Alt", "noSnap"],
                ["F11", "fullscreen"],
                ["Ctrl \\", "panels"],
              ] as const
            ).map(([keys, key]) => (
              <li key={key} className="flex items-center justify-between gap-2">
                <span>{t(`shortcuts.${key}`)}</span>
                <Kbd>{keys}</Kbd>
              </li>
            ))}
          </ul>
        </Group>
      </div>
    );
  }

  const id = layer.id;
  const patch = (fn: (l: Layer) => Layer, transient = false) => actions.update(id, fn, transient);
  const setT = (fn: (t: Transform) => Transform, transient = false) =>
    patch((l) => (hasTransform(l) ? { ...l, transform: fn(l.transform) } : l), transient);

  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-y-auto">
      <Group>
        <label className="flex flex-col gap-1">
          <span className="text-xs text-fg-subtle">{t("inspector.name")}</span>
          <Input
            value={layer.name}
            onChange={(e) => patch((l) => ({ ...l, name: e.target.value }), true)}
            onBlur={actions.commit}
            className="h-7 text-xs"
          />
        </label>
        <ModeControl
          modes={modes}
          mode={layer.mode}
          color={layer.color}
          showColor={layer.kind !== "image"}
          onMode={(mode) => patch((l) => ({ ...l, mode }))}
          onColor={(color) => {
            patch((l) => ({ ...l, color }), true);
            actions.commitSoon();
          }}
        />
        <Row label={t("inspector.opacity")}>
          <Slider
            className="w-28"
            min={0}
            max={100}
            step={1}
            value={[Math.round(layer.opacity * 100)]}
            onValueChange={([v]) => patch((l) => ({ ...l, opacity: (v ?? 100) / 100 }), true)}
            onValueCommit={actions.commit}
            aria-label={t("inspector.opacity")}
          />
          <span className="w-9 text-right text-xs text-fg-muted tabular-nums">
            {Math.round(layer.opacity * 100)}%
          </span>
        </Row>
      </Group>

      {layer.kind === "text" ? (
        <Group title={t("inspector.text")}>
          <Input
            value={layer.text}
            onChange={(e) => patch((l) => (l.kind === "text" ? { ...l, text: e.target.value } : l), true)}
            onBlur={actions.commit}
            className="h-8"
            aria-label={t("inspector.text")}
          />
          <Select
            value={layer.font}
            onValueChange={(font) => patch((l) => (l.kind === "text" ? { ...l, font } : l))}
            options={FONT_FAMILIES.map((f) => ({
              value: f,
              label: <span style={{ fontFamily: `"${f}"` }}>{f}</span>,
            }))}
            className="h-7 text-xs"
          />
          <div className="flex items-center gap-1.5">
            <Select
              value={String(layer.weight)}
              onValueChange={(w) => patch((l) => (l.kind === "text" ? { ...l, weight: Number(w) } : l))}
              options={[300, 400, 500, 600, 700, 800, 900].map((w) => ({
                value: String(w),
                label: t(`weight.${w}`),
              }))}
              className="h-7 flex-1 text-xs"
            />
            <Tooltip content={t("inspector.italic")}>
              <Button
                size="icon-sm"
                variant={layer.italic ? "secondary" : "ghost"}
                aria-pressed={layer.italic}
                aria-label={t("inspector.italic")}
                onClick={() => patch((l) => (l.kind === "text" ? { ...l, italic: !l.italic } : l))}
              >
                <Italic />
              </Button>
            </Tooltip>
          </div>
        </Group>
      ) : null}

      {layer.kind === "shape" ? (
        <Group title={t("inspector.shape")}>
          <Segmented<ShapeKind>
            size="sm"
            value={layer.shape}
            onValueChange={(shape) => patch((l) => (l.kind === "shape" ? { ...l, shape } : l))}
            options={shapeKinds.map((s) => ({ value: s, label: t(`shape.${s}`) }))}
            className="w-full [&>button]:flex-1 [&>button]:justify-center"
          />
          {layer.shape === "rect" ? (
            <Row label={t("inspector.radius")}>
              <Slider
                className="w-28"
                min={0}
                max={50}
                step={1}
                value={[Math.round(layer.radius * 100)]}
                onValueChange={([v]) =>
                  patch((l) => (l.kind === "shape" ? { ...l, radius: (v ?? 0) / 100 } : l), true)
                }
                onValueCommit={actions.commit}
                aria-label={t("inspector.radius")}
              />
            </Row>
          ) : null}
        </Group>
      ) : null}

      {hasTransform(layer) ? (
        <Group title={t("inspector.transform")}>
          <div className="grid grid-cols-2 gap-x-3 gap-y-1.5">
            {(
              [
                ["x", "X"],
                ["y", "Y"],
                ["w", t("inspector.width")],
                ["h", t("inspector.height")],
              ] as const
            ).map(([key, label]) => (
              <div key={key} className="flex items-center justify-between gap-1.5">
                <span className="text-xs text-fg-muted">{label}</span>
                <NumberField
                  label={label}
                  value={pct(layer.transform[key])}
                  suffix="%"
                  step={0.5}
                  onChange={(v) =>
                    setT((tr) => {
                      const next = v / 100;
                      if ((key === "w" || key === "h") && next <= 0) return tr;
                      return { ...tr, [key]: next };
                    }, true)
                  }
                  onCommit={actions.commit}
                />
              </div>
            ))}
          </div>
          <Row label={t("inspector.rotation")}>
            <Slider
              className="w-24"
              min={-180}
              max={180}
              step={1}
              value={[Math.round(layer.transform.rotation)]}
              onValueChange={([v]) => setT((tr) => ({ ...tr, rotation: v ?? 0 }), true)}
              onValueCommit={actions.commit}
              aria-label={t("inspector.rotation")}
            />
            <NumberField
              label={t("inspector.rotation")}
              value={Math.round(layer.transform.rotation * 10) / 10}
              suffix="°"
              onChange={(v) => setT((tr) => ({ ...tr, rotation: normalizeAngle(v) }), true)}
              onCommit={actions.commit}
            />
          </Row>
          <div className="flex flex-wrap gap-1">
            <Tooltip content={t("inspector.flipX")}>
              <Button
                size="icon-sm"
                variant={layer.transform.flipX ? "secondary" : "ghost"}
                aria-label={t("inspector.flipX")}
                onClick={() => setT((tr) => ({ ...tr, flipX: !tr.flipX }))}
              >
                <FlipHorizontal2 />
              </Button>
            </Tooltip>
            <Tooltip content={t("inspector.flipY")}>
              <Button
                size="icon-sm"
                variant={layer.transform.flipY ? "secondary" : "ghost"}
                aria-label={t("inspector.flipY")}
                onClick={() => setT((tr) => ({ ...tr, flipY: !tr.flipY }))}
              >
                <FlipVertical2 />
              </Button>
            </Tooltip>
            <Tooltip content={t("inspector.center")}>
              <Button
                size="icon-sm"
                variant="ghost"
                aria-label={t("inspector.center")}
                onClick={() => setT((tr) => ({ ...tr, x: 0.5, y: 0.5 }))}
              >
                <AlignCenter />
              </Button>
            </Tooltip>
            <Tooltip content={t("inspector.fitWidth")}>
              <Button
                size="icon-sm"
                variant="ghost"
                aria-label={t("inspector.fitWidth")}
                onClick={() =>
                  setT((tr) => ({ ...tr, x: 0.5, w: 1, h: (tr.h / tr.w) * aspect, rotation: 0 }))
                }
              >
                <Maximize2 />
              </Button>
            </Tooltip>
          </div>
        </Group>
      ) : null}

      <Group>
        <div className={cn("grid grid-cols-4 gap-1")}>
          <Tooltip content={t("inspector.up")}>
            <Button
              size="sm"
              variant="ghost"
              aria-label={t("inspector.up")}
              onClick={() => actions.move(id, 1)}
            >
              <ArrowUp />
            </Button>
          </Tooltip>
          <Tooltip content={t("inspector.down")}>
            <Button
              size="sm"
              variant="ghost"
              aria-label={t("inspector.down")}
              onClick={() => actions.move(id, -1)}
            >
              <ArrowDown />
            </Button>
          </Tooltip>
          <Tooltip content={t("inspector.duplicate")}>
            <Button
              size="sm"
              variant="ghost"
              aria-label={t("inspector.duplicate")}
              onClick={() => actions.duplicate(id)}
            >
              <Copy />
            </Button>
          </Tooltip>
          <Tooltip content={t("inspector.delete")}>
            <Button
              size="sm"
              variant="ghost"
              aria-label={t("inspector.delete")}
              onClick={() => actions.remove(id)}
              className="hover:text-danger"
            >
              <Trash2 />
            </Button>
          </Tooltip>
        </div>
      </Group>
      <BaseCoatGroup base={base} modes={modes} actions={actions} />
    </div>
  );
}
