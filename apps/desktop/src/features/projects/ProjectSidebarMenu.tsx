import { WorkflowNavigation } from "@/features/workflow/navigation";
import { useContext, useRef, useState, type ReactElement } from "react";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import {
  focusableRecordTarget,
  openRecordTarget,
} from "@/lib/context-menu-policy";
import { useChatRequests } from "@/features/chats/chat-contexts";
import { requestNewTicket } from "@/features/tickets/new-ticket-request";
import { allowRemoval } from "@/lib/removal-guard";
import { useCopy } from "@/components/ui/use-copy";
import { useStatusLine } from "@/components/ui/use-status-line";
import type { Project } from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import { workspaceClient } from "@/lib/api/workspace";
import { fileManagerName } from "@/lib/platform";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { SidebarContext } from "@/components/ui/use-sidebar";
import { ProjectActionRows } from "./ProjectActionRows";
import { LazyProjectFormDialog } from "./LazyProjectFormDialog";
import { useProjectLifecycle } from "./useProjectLifecycle";

/**
 * A sidebar Project item that opens the Project's shared actions on
 * right-click or Shift+F10. Edit uses the Projects page's own dialog, and
 * Archive its shared lifecycle (same messages, Undo and failures).
 */
export function ProjectSidebarMenu({
  project,
  active,
  onOpen,
  onChange,
  onCommitted,
  newTicketDisabledReason = null,
  children,
}: {
  project: Project;
  active: boolean;
  onOpen: () => void;
  /** Refreshes the workspace after an edit or an archive. */
  onChange: () => Promise<void>;
  onCommitted?: ((project: Project) => void) | undefined;
  /** Why New ticket can't open now, if it can't. */
  newTicketDisabledReason?: string | null;
  children: ReactElement;
}) {
  const statusLine = useStatusLine();
  const { copy } = useCopy();
  const { requestChat } = useChatRequests();
  const openSettings = useContext(SettingsNavigation);
  const openWorkflow = useContext(WorkflowNavigation);
  const sidebar = useContext(SidebarContext);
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
  return (
    <>
      <ContextMenuTarget
        label={`${project.name} actions`}
        selected={active}
        menu={() => (
          <ProjectActionRows
            actions={{
              open: { run: onOpen, key: true },
              showInFinder: {
                run: reveal,
                ...(!checkout && { reason: "No checkout is registered." }),
              },
              ...(!archived && {
                newTicket: {
                  run: () =>
                    void requestNewTicket({ body: "", project: project.id }),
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
                edit: () => {
                  anchor.current = openRecordTarget();
                  setEditMounted(true);
                  setEditing(true);
                },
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
              copyId: () =>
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
                ),
              archive: {
                archived,
                run: () => {
                  if (!archived && !allowRemoval(lastArchive)) return;
                  void lifecycle.change(project, !archived);
                },
              },
            }}
          />
        )}
      >
        {children}
      </ContextMenuTarget>
      {editMounted && (
        <LazyProjectFormDialog
          open={editing}
          project={project}
          onOpenChange={setEditing}
          onExitComplete={() => setEditMounted(false)}
          resolveReturnFocus={() => focusableRecordTarget(anchor.current)}
          onSaved={() => void onChange()}
        />
      )}
    </>
  );
}
