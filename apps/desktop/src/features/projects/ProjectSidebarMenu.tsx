import type { ReactElement } from "react";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { useCopy } from "@/components/ui/use-copy";
import { useStatusLine } from "@/components/ui/use-status-line";
import type { Project } from "@/lib/api/client";
import { describeFailure } from "@/lib/api/describe-failure";
import { workspaceClient } from "@/lib/api/workspace";
import { fileManagerName } from "@/lib/platform";
import { ProjectActionRows } from "./ProjectActionRows";

/**
 * A sidebar Project item that opens the Project's shared actions on
 * right-click or Shift+F10. Edit and Archive live on the Projects page, which
 * owns their dialogs and focus recovery.
 */
export function ProjectSidebarMenu({
  project,
  active,
  onOpen,
  children,
}: {
  project: Project;
  active: boolean;
  onOpen: () => void;
  children: ReactElement;
}) {
  const statusLine = useStatusLine();
  const { copy } = useCopy();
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
          }}
        />
      )}
    >
      {children}
    </ContextMenuTarget>
  );
}
