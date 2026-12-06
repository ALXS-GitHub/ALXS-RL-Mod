import { Plus, X } from "lucide-react";
import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { Input } from "@/components/ui/input";
import type { ReplayEntry } from "../api";
import { useUpdateMeta } from "../queries";

/** Mirrors `replays::meta::{MAX_TAGS, MAX_TAG_CHARS}`. */
const MAX_TAGS = 16;
const MAX_TAG_CHARS = 32;

/** Inline tag list: remove with ×, add with Enter. Suggests existing tags. */
export function TagEditor({ replay, known }: { replay: ReplayEntry; known: readonly string[] }) {
  const { t } = useTranslation("replays");
  const meta = useUpdateMeta();
  const [draft, setDraft] = useState("");
  const listId = useId();
  const tags = replay.meta.tags;

  const save = (next: string[]) => meta.mutate({ entry: replay, patch: { tags: next } });
  const add = () => {
    const tag = draft.trim();
    setDraft("");
    if (!tag || tags.some((x) => x.toLowerCase() === tag.toLowerCase())) return;
    save([...tags, tag]);
  };

  return (
    <div className="flex flex-wrap items-center gap-1.5">
      {tags.map((tag) => (
        <span
          key={tag}
          className="inline-flex h-6 items-center gap-1 rounded-[5px] border border-line bg-white/[0.04] pr-1 pl-2 text-xs"
        >
          {tag}
          <button
            type="button"
            aria-label={t("tags.remove", { tag })}
            onClick={() => save(tags.filter((x) => x !== tag))}
            className="grid size-4 place-items-center rounded-[3px] text-fg-subtle hover:bg-white/10 hover:text-fg"
          >
            <X className="size-3" />
          </button>
        </span>
      ))}
      {tags.length < MAX_TAGS ? (
        <form
          className="relative"
          onSubmit={(e) => {
            e.preventDefault();
            add();
          }}
        >
          <Plus className="pointer-events-none absolute top-1/2 left-2 size-3 -translate-y-1/2 text-fg-subtle" />
          <Input
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onBlur={add}
            maxLength={MAX_TAG_CHARS}
            placeholder={t("tags.add")}
            list={listId}
            className="h-6 w-36 pl-6 text-xs"
          />
          <datalist id={listId}>
            {known
              .filter((k) => !tags.includes(k))
              .map((k) => (
                <option key={k} value={k} />
              ))}
          </datalist>
        </form>
      ) : null}
    </div>
  );
}
