import { useEffect, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { LazyProjectFormDialog } from "@/features/projects/LazyProjectFormDialog";
import { useProjectRemoteDetection } from "@/features/projects/use-project-remote-detection";
import { toFailure } from "@/lib/api/bridge-failure";
import type { Project } from "@/lib/api/client";
import { sourcesClient } from "@/lib/api/sources";
import { useWorkspaceChange } from "@/lib/workspace-change";

/** The project's header offers setup after Skip, or a remote for a legacy project. */
export function ProjectRemoteNote({
  project,
  sourceRevision,
  onConnectSource,
  onProjectChange,
}: {
  project: Project | undefined;
  sourceRevision: string;
  onConnectSource: (projectId: string) => void;
  onProjectChange: () => void;
}) {
  const [dismissed, setDismissed] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const [editing, setEditing] = useState(false);
  const [editMounted, setEditMounted] = useState(false);
  const [savedProject, setSavedProject] = useState<Project | null>(null);
  const version = useWorkspaceChange();
  const [source, setSource] = useState<{
    key: string;
    action: "setup" | "backfill" | "none";
  } | null>(null);
  const { detection } = useProjectRemoteDetection(
    project && !project.remote ? project.path : "",
  );
  const { suggested, candidates } = detection;
  const projectId = project?.id;
  const remote = project?.remote;
  const key = remote ? JSON.stringify([projectId, remote]) : "";
  useEffect(() => {
    if (!projectId || !key) return;
    let current = true;
    async function readSourceAction(projectId: string) {
      const candidates = await sourcesClient.projectSourceCandidates(projectId);
      if (!candidates.length) return "setup";
      const results = await Promise.allSettled(
        candidates.map(({ source }) =>
          sourcesClient.previewConnectSource(source, projectId),
        ),
      );
      const previews = results.flatMap((result) =>
        result.status === "fulfilled" ? [result.value] : [],
      );
      const listed = previews.filter(
        ({ source }) => source === "already_listed",
      );
      if (listed.length)
        return listed.some(({ tickets }) => tickets.length)
          ? "backfill"
          : "none";
      return previews.length ? "setup" : "none";
    }
    void readSourceAction(projectId).then(
      (action) => current && setSource({ key, action }),
      (reason) =>
        current &&
        setSource({
          key,
          action:
            toFailure(reason).code === "project_source_host_mismatch"
              ? "setup"
              : "none",
        }),
    );
    return () => {
      current = false;
    };
  }, [key, projectId, sourceRevision, version]);
  if (!project) return null;

  const legacy = !remote && (suggested !== null || candidates.length > 0);
  const action = key !== "" && source?.key === key ? source.action : "none";
  const noticeKey = legacy
    ? JSON.stringify([projectId, suggested, candidates])
    : JSON.stringify([key, action]);
  const show = (legacy || action !== "none") && !dismissed.has(noticeKey);
  return (
    <>
      {show && (
        <Alert role="status" size="compact" className="mx-4 my-2">
          <AlertDescription>
            {legacy
              ? suggested
                ? `Detected ${suggested}.`
                : "Detected checkout remotes."
              : action === "backfill"
                ? "Existing source tickets can be linked to this project."
                : "Issues from this repository aren't being imported."}{" "}
            <Button
              type="button"
              variant="link"
              size="inline"
              onClick={(event) => {
                event.currentTarget.focus();
                if (legacy) {
                  setEditMounted(true);
                  setEditing(true);
                } else onConnectSource(project.id);
              }}
            >
              {legacy
                ? "Set as remote?"
                : action === "backfill"
                  ? "Review links"
                  : "Set up"}
            </Button>
          </AlertDescription>
          <IconButton
            label="Dismiss Project remote note"
            onClick={() => setDismissed((old) => new Set(old).add(noticeKey))}
          >
            <DesktopIcon name="X" size="inherit" />
          </IconButton>
        </Alert>
      )}
      {legacy && editMounted && (
        <LazyProjectFormDialog
          key={project.id}
          open={editing}
          project={project}
          {...(suggested && { initialRemote: suggested })}
          onOpenChange={setEditing}
          onSaved={setSavedProject}
          onExitComplete={() => {
            setEditMounted(false);
            if (!savedProject) return;
            setSavedProject(null);
            onProjectChange();
            if (savedProject.remote) onConnectSource(savedProject.id);
          }}
        />
      )}
    </>
  );
}
