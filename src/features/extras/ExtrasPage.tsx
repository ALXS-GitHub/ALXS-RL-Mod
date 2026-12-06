import { Link } from "@tanstack/react-router";
import { ArrowRight, Clapperboard, Puzzle } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { GlassCard } from "@/components/ui/glass";
import { Page, PageHeader } from "@/components/ui/layout";
import { BakkesCard } from "./components/BakkesCard";

export function ExtrasPage() {
  const { t } = useTranslation("extras");
  return (
    <Page>
      <PageHeader icon={Puzzle} eyebrow={t("eyebrow")} title={t("title")} subtitle={t("subtitle")} />
      <div className="grid gap-4 @5xl:grid-cols-[minmax(0,1fr)_360px]">
        <BakkesCard />
        <GlassCard interactive={false} className="flex h-fit flex-col gap-2 p-4">
          <div className="flex items-center gap-2.5">
            <Clapperboard className="size-4 text-fg-subtle" />
            <h2 className="text-sm font-semibold">{t("replays.title")}</h2>
          </div>
          <p className="text-[13px] text-fg-muted">{t("replays.moved")}</p>
          <Button asChild size="sm" variant="secondary" className="w-fit">
            <Link to="/replays">
              {t("replays.open")}
              <ArrowRight />
            </Link>
          </Button>
        </GlassCard>
      </div>
    </Page>
  );
}
