import { PenTool } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { ErrorState } from "@/components/ui/feedback";
import { Page, PageHeader } from "@/components/ui/layout";
import { notify } from "@/components/ui/toast";
import { useUi } from "@/stores/ui";
import { type EditorBody, editorApi } from "./api";
import { StartScreen } from "./components/StartScreen";
import { type Session, Workspace } from "./components/Workspace";
import { newDoc, newId, parseDoc } from "./model/doc";
import { useDeleteProject, useEditorProjects, useEditorTargets } from "./queries";

/**
 * Sticker & ball editor (ARM-6/7/8): layers over the car body or the ball
 * texture, live 3D preview, then a pack of the decal / ball library that
 * the existing apply commands put in game.
 */
export function EditorPage() {
  const { t } = useTranslation("editor");
  const targets = useEditorTargets();
  const projects = useEditorProjects();
  const deleteProject = useDeleteProject();
  const [session, setSession] = useState<Session | null>(null);
  const [opening, setOpening] = useState<string | null>(null);
  const focus = useUi((s) => s.focusMode);

  const bodyOf = (id: number | null): EditorBody | null =>
    id === null ? null : (targets.data?.bodies.find((b) => b.bodyId === id) ?? null);
  const body = session ? bodyOf(session.doc.bodyId) : null;
  const modelTarget = session
    ? session.doc.kind === "ball"
      ? (targets.data?.ball.modelTarget ?? "ball")
      : (body?.modelTarget ?? "")
    : null;

  const openProject = async (id: string) => {
    setOpening(id);
    try {
      const data = await editorApi.load(id);
      const doc = parseDoc(data.doc);
      if (!doc) throw new Error(t("start.unreadable"));
      setSession({ id: data.id, name: data.name, doc, assets: data.assets, saved: true });
    } catch (err) {
      notify.error(err);
    } finally {
      setOpening(null);
    }
  };

  const newSession = (kind: "decal" | "ball", b: EditorBody | null) =>
    setSession({
      id: newId(),
      name:
        kind === "ball" ? t("defaults.ballProject") : t("defaults.carProject", { body: b?.bodyName ?? "" }),
      doc: newDoc(kind, b?.bodyId ?? null),
      assets: [],
      saved: false,
    });

  return (
    <Page
      className={
        session ? (focus ? "h-full max-w-none gap-3 p-2" : "max-w-none gap-3 px-5 pt-5 pb-5") : undefined
      }
    >
      {session ? null : (
        <PageHeader
          icon={PenTool}
          eyebrow={t("eyebrow")}
          title={
            <span className="flex items-center gap-2.5">
              {t("title")}
              <Badge tone="warning">{t("experimental")}</Badge>
            </span>
          }
          subtitle={t("subtitle")}
        />
      )}
      {targets.error ? <ErrorState error={targets.error} onRetry={() => void targets.refetch()} /> : null}
      {session && modelTarget !== null ? (
        <Workspace
          key={session.id}
          session={session}
          body={body}
          modelTarget={modelTarget}
          onClose={() => {
            setSession(null);
            void projects.refetch();
          }}
        />
      ) : (
        <StartScreen
          targets={targets.data}
          projects={projects.data}
          projectsLoading={projects.isLoading}
          projectsError={projects.error}
          onRetry={() => void projects.refetch()}
          onNewCar={(b) => newSession("decal", b)}
          onNewBall={() => newSession("ball", null)}
          onOpen={(id) => void openProject(id)}
          onDelete={(id) => deleteProject.mutate(id)}
          opening={opening}
        />
      )}
    </Page>
  );
}
