import { useCallback, useState, type ReactElement } from "react";
import { lazyView } from "@/app/lazy-view";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import type { Project } from "@/lib/api/client";
import type { ProjectMenuAction } from "./ProjectSidebarMenuBody";

const LazyProjectSidebarMenuBody = lazyView(() =>
  import("./ProjectSidebarMenuBody").then(
    (module) => module.ProjectSidebarMenuBody,
  ),
);

const LazyProjectSidebarMenuHost = lazyView(() =>
  import("./ProjectSidebarMenuBody").then(
    (module) => module.ProjectSidebarMenuHost,
  ),
);

const preloadProjectSidebarMenu = () =>
  LazyProjectSidebarMenuBody.isLoaded() && LazyProjectSidebarMenuHost.isLoaded()
    ? undefined
    : Promise.all([
        LazyProjectSidebarMenuBody.preload(),
        LazyProjectSidebarMenuHost.preload(),
      ]);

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
  const [activated, setActivated] = useState(false);
  const [pendingAction, setPendingAction] = useState<ProjectMenuAction | null>(
    null,
  );
  const clearAction = useCallback(() => setPendingAction(null), []);

  return (
    <>
      <ContextMenuTarget
        label={`${project.name} actions`}
        selected={active}
        preload={preloadProjectSidebarMenu}
        onOpenChange={(next) => {
          if (next) setActivated(true);
        }}
        menu={() => (
          <LazyProjectSidebarMenuBody
            project={project}
            onOpen={onOpen}
            newTicketDisabledReason={newTicketDisabledReason}
            onAction={setPendingAction}
          />
        )}
      >
        {children}
      </ContextMenuTarget>
      {activated && (
        <LazyProjectSidebarMenuHost
          project={project}
          onChange={onChange}
          onCommitted={onCommitted}
          pendingAction={pendingAction}
          onClearAction={clearAction}
        />
      )}
    </>
  );
}
