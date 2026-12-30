import { useContext, useEffect, useRef, useState } from "react";
import { useCopy } from "@/components/ui/use-copy";
import { SidebarContext } from "@/components/ui/use-sidebar";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useChatRequests } from "@/features/chats/chat-contexts";
import { requestNewTicket } from "@/features/tickets/new-ticket-request";
import { WorkflowNavigation } from "@/features/workflow/navigation";
import type { Project } from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import { workspaceClient } from "@/lib/api/workspace";
import {
  focusableRecordTarget,
  openRecordTarget,
} from "@/lib/context-menu-policy";
import { fileManagerName } from "@/lib/platform";
import { allowRemoval } from "@/lib/removal-guard";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { useSteady } from "@/lib/steady";
import { LazyProjectFormDialog } from "./LazyProjectFormDialog";
import { ProjectActionRows } from "./ProjectActionRows";
import { useProjectLifecycle } from "./useProjectLifecycle";

export type ProjectMenuAction =
  | { kind: "reveal" }
  | { kind: "edit"; anchor: HTMLElement | null }
  | { kind: "copyId" }
  | { kind: "archive" };

export function ProjectSidebarMenuBody({
  project,
  onOpen,
  newTicketDisabledReason = null,
  onAction,
}: {
  project: Project;
  onOpen: () => void;
  newTicketDisabledReason?: string | null;
  onAction: (action: ProjectMenuAction) => void;
}) {
  const { requestChat } = useChatRequests();
  const openSettings = useContext(SettingsNavigation);
  const openWorkflow = useContext(WorkflowNavigation);
  const sidebar = useContext(SidebarContext);
  const archived = Boolean(project.archived);
  const checkout = project.path || project.paths[0];

  return (
    <ProjectActionRows
      actions={{
        open: { run: onOpen, key: true },
        showInFinder: {
          run: () => onAction({ kind: "reveal" }),
          ...(!checkout && { reason: "No checkout is registered." }),
        },
        ...(!archived && {
          newTicket: {
            run: () => void requestNewTicket({ body: "", project: project.id }),
            ...(newTicketDisabledReason && {
              reason: newTicketDisabledReason,
            }),
          },
          newChat: () =>
            requestChat({
              kind: "new",
              start: {
                project: {
                  kind: "project",
                  id: project.id,
                  title: project.name,
                },
                folder: checkout ?? null,
              },
            }),
          edit: () => onAction({ kind: "edit", anchor: openRecordTarget() }),
          ...(openSettings && {
            instructions: () =>
              openSettings("instructions", { projectId: project.id }),
          }),
          ...(openWorkflow && {
            workflow: () => {
              // The menu row is no sidebar button: close the narrow sheet here.
              sidebar?.setOpenMobile(false);
              openWorkflow(project.id);
            },
          }),
        }),
        copyId: () => onAction({ kind: "copyId" }),
        archive: {
          archived,
          run: () => onAction({ kind: "archive" }),
        },
      }}
    />
  );
}

export function ProjectSidebarMenuHost({
  project,
  onChange,
  onCommitted,
  pendingAction,
  onClearAction,
}: {
  project: Project;
  onChange: () => Promise<void>;
  onCommitted?: ((project: Project) => void) | undefined;
  pendingAction: ProjectMenuAction | null;
  onClearAction: () => void;
}) {
  const statusLine = useStatusLine();
  const { copy } = useCopy();
  const lifecycle = useProjectLifecycle(onChange, onCommitted);
  const lastArchive = useRef(0);
  const anchor = useRef<HTMLElement | null>(null);
  const [editing, setEditing] = useState(false);
  const [editMounted, setEditMounted] = useState(false);
  const archived = Boolean(project.archived);
  const checkout = project.path || project.paths[0];

  const reveal = () =>
    void workspaceClient.reveal(checkout ?? "").catch((reason: unknown) => {
      const failure = describeFailure(
        reason,
        `show it in ${fileManagerName()}`,
      );
      statusLine.show({
        tone: "error",
        message: `${failure.title}. ${failure.sentence}`,
        details: failure.details,
        ...(failure.action === "retry" && {
          action: { label: "Retry", run: reveal },
        }),
      });
    });

  const runAction = useSteady((action: ProjectMenuAction) => {
    switch (action.kind) {
      case "reveal":
        reveal();
        break;
      case "edit":
        anchor.current = action.anchor;
        setEditMounted(true);
        setEditing(true);
        break;
      case "copyId":
        void copy("Project ID", project.id).then((done) =>
          statusLine.show(
            done
              ? { message: `Copied the project ID of ${project.name}` }
              : {
                  tone: "error",
                  message:
                    "Couldn't copy the project ID. Your clipboard refused it.",
                },
          ),
        );
        break;
      case "archive":
        if (!archived && !allowRemoval(lastArchive)) return;
        void lifecycle.change(project, !archived);
        break;
    }
  });

  useEffect(() => {
    if (!pendingAction) return;
    onClearAction();
    runAction(pendingAction);
  }, [pendingAction, onClearAction, runAction]);

  if (!editMounted) return null;
  return (
    <LazyProjectFormDialog
      open={editing}
      project={project}
      onOpenChange={setEditing}
      onExitComplete={() => setEditMounted(false)}
      resolveReturnFocus={() => focusableRecordTarget(anchor.current)}
      onSaved={() => void onChange()}
    />
  );
}
