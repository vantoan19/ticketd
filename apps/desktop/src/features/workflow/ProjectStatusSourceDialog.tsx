import { useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert, FailureState } from "@/components/ui/failure-alert";
import type { Project } from "@/lib/api/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  projectStatusSourceClient as client,
  type ProjectStatusSource,
  type ProjectStatusSourceChange,
  type ProjectStatusSourcePreview,
} from "@/lib/api/project-status-source";
import { plural } from "@/lib/format";
import { read, skip, useRead } from "@/lib/workspace-reads";

const impactRead = read({
  key: "project-status-source-impact",
  call: ({
    projectId,
    source,
  }: {
    projectId: string;
    source: ProjectStatusSource;
  }) => client.preview(projectId, source),
  failure: "preview the Project status change",
});

export function ProjectStatusSourceDialog({
  project,
  projects,
  initialSource,
  onWorkspace,
  onApplied,
  onClose,
}: {
  project: Project;
  projects: readonly Project[];
  initialSource?: ProjectStatusSource;
  onWorkspace: () => void;
  onApplied: (receipt: ProjectStatusSourceChange) => Promise<void>;
  onClose: () => void;
}) {
  const [source, setSource] = useState(initialSource);
  const preview = useRead(
    impactRead,
    source ? { projectId: project.id, source } : skip,
  );
  const [changed, setChanged] = useState<ProjectStatusSourcePreview>();
  const [failure, setFailure] = useState<FailureDescription>();
  const [busy, setBusy] = useState(false);
  const writing = useRef(false);
  const impact = changed ?? preview.value;
  const alreadyUsingSource = Boolean(impact && impact.from === impact.to);
  const name = project.name;
  const title =
    source === "private"
      ? `Give ${name} its own statuses?`
      : source === "workspace"
        ? `Use Workspace statuses in ${name}?`
        : source === "built_in"
          ? `Use built-in statuses in ${name}?`
          : "Who should this change apply to?";
  const sharing = projects.filter(
    ({ id, status_source }) =>
      id === project.id || status_source === "workspace",
  );
  const reach =
    sharing.length > 3
      ? `${sharing.length} Projects and tickets without a Project`
      : new Intl.ListFormat().format([
          ...sharing.map(({ name }) => name),
          "tickets without a Project",
        ]);

  async function apply() {
    if (!source || !impact || writing.current) return;
    writing.current = true;
    setBusy(true);
    setFailure(undefined);
    try {
      const result = await client.change(project.id, source, impact);
      if (result.result === "changed") setChanged(result.value);
      else await onApplied(result.value);
    } catch (error) {
      setFailure(describeFailure(error, "change the Project’s status source"));
    } finally {
      writing.current = false;
      setBusy(false);
    }
  }

  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={title}
      description={source ? undefined : `${name} uses Workspace statuses.`}
      size="sm"
      initialFocus={source ? "cancel" : "first"}
      primaryLabel={
        alreadyUsingSource
          ? "Keep current statuses"
          : source === "private"
            ? `Create ${name}’s copy`
            : source === "workspace"
              ? "Use Workspace statuses"
              : source === "built_in"
                ? "Use built-in statuses"
                : null
      }
      blockedReason={
        !source || impact ? null : preview.failure ? "" : "Calculating impact…"
      }
      busy={busy}
      error={failure && <FailureAlert size="compact" failure={failure} />}
      onSubmit={() => void apply()}
    >
      <div className="grid gap-3">
        {!source && (
          <>
            <Button
              variant="outline"
              className="h-auto min-w-0 justify-start py-2 whitespace-normal wrap-anywhere"
              onClick={onWorkspace}
            >
              <span className="grid gap-1 text-start">
                <span>Change for the Workspace</span>
                <span className="text-muted-foreground">Used by {reach}.</span>
              </span>
            </Button>
            <Button
              variant="outline"
              className="h-auto min-w-0 justify-start py-2 whitespace-normal wrap-anywhere"
              onClick={() => setSource("private")}
            >
              <span className="grid gap-1 text-start">
                <span>Change only for {name}</span>
                <span className="text-muted-foreground">
                  Start with a copy. Tickets keep their current status.
                </span>
              </span>
            </Button>
          </>
        )}
        {changed && (
          <p role="status">
            Impact changed. Review the updated counts and confirm again.
          </p>
        )}
        {preview.failure && !impact && (
          <FailureState
            size="inline"
            failure={preview.failure}
            onRetry={preview.retry}
          />
        )}
        {impact && (
          <>
            {alreadyUsingSource ? (
              <p>
                {name} already uses these statuses. Its tickets keep their
                current status.
              </p>
            ) : source === "private" ? (
              <p>
                {name} starts with a copy of{" "}
                {impact.from === "workspace"
                  ? "the Workspace’s"
                  : "the built-in"}{" "}
                statuses. Tickets keep their current status.
              </p>
            ) : (
              <p>
                {plural(impact.affected_tickets, "ticket")} will change status
                in {name}.
                {impact.affected_trashed_tickets > 0 &&
                  ` ${impact.affected_trashed_tickets} in Trash.`}
              </p>
            )}
            {impact.samples.length > 0 && (
              <ul aria-label="Tickets changing status">
                {impact.samples.map((ticket) => (
                  <li key={ticket.reference}>
                    {ticket.reference} · {ticket.from} → {ticket.to}
                  </li>
                ))}
              </ul>
            )}
            {impact.affected_tickets > 0 && (
              <p>Ticket moves during this change won’t start Automations.</p>
            )}
            {impact.automations > 0 && (
              <>
                <p>
                  {impact.from === "workspace"
                    ? `These Automations will no longer start for tickets in ${name}.`
                    : `Coverage for ${plural(impact.automations, "Automation")} will change in ${name}.`}
                </p>
                <ul
                  aria-label={
                    impact.from === "workspace"
                      ? "Automations losing coverage"
                      : "Automations with changed coverage"
                  }
                >
                  {impact.automation_names.map((name, index) => (
                    <li key={`${index}:${name}`}>{name}</li>
                  ))}
                </ul>
              </>
            )}
          </>
        )}
      </div>
    </DialogShell>
  );
}
