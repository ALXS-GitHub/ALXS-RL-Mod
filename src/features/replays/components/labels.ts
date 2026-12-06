import { useTranslation } from "react-i18next";
import { KNOWN_PLAYLISTS } from "../lib";

/** Chart colours for the two teams: the validated dark-surface steps. */
export const TEAM_COLORS = ["#338ced", "#e76624"] as const;
/** Three-part splits (thirds, surfaces): validated set, never the team hues. */
export const PART_COLORS = ["#00a888", "#d28e05", "#9887ef"] as const;

export function teamColor(team: number): string {
  return TEAM_COLORS[team === 1 ? 1 : 0];
}

/** Localised formatters for the replays feature. */
export function useFormat() {
  const { t, i18n } = useTranslation("replays");
  const locale = i18n.language === "fr" ? "fr-FR" : "en-US";
  const num = (n: number, digits = 0) =>
    new Intl.NumberFormat(locale, { maximumFractionDigits: digits, minimumFractionDigits: digits }).format(n);
  const pct = (n: number) =>
    new Intl.NumberFormat(locale, { style: "percent", maximumFractionDigits: 0 }).format(n / 100);
  const clock = (seconds: number | null | undefined) => {
    if (seconds === null || seconds === undefined) return "--:--";
    const s = Math.max(0, Math.round(seconds));
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
  };
  const date = (d: Date) =>
    new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "short" }).format(d);
  const modeLabel = (key: string) => {
    if (key.startsWith("p:")) {
      const id = Number(key.slice(2));
      return (KNOWN_PLAYLISTS as readonly number[]).includes(id)
        ? t(`playlists.${id}`)
        : t("playlistId", { id });
    }
    if (key.startsWith("t:")) {
      const type = key.slice(2);
      return t(`matchTypes.${type}`, { defaultValue: type });
    }
    return t("filters.unknownMode");
  };
  return { num, pct, clock, date, modeLabel };
}
