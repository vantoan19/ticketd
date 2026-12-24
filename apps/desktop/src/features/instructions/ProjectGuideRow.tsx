import { BookOpenText, Layers, X } from "lucide-react";
import type { Ref } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type { DocumentSummary } from "@/features/documents/api";
import {
  SettingsListFooter,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { listTime } from "@/lib/format";
import type {
  ProjectInstructions,
  ProjectWorkflowGuideChoice,
  WorkspaceInstructions,
} from "./api";

export function ProjectGuideRow({
  project,
  workspace,
  readOnly,
  blocked,
  busy,
  changeButtonRef,
  onOpen,
  onChoose,
  onRestore,
}: {
  project: ProjectInstructions;
  workspace: WorkspaceInstructions | undefined;
  readOnly: boolean;
  blocked: boolean;
  busy: boolean;
  changeButtonRef: Ref<HTMLButtonElement>;
  onOpen: (guide: DocumentSummary, button: HTMLButtonElement) => void;
  onChoose: (choice: ProjectWorkflowGuideChoice) => void;
  onRestore: (guide: DocumentSummary) => void;
}) {
  const {
    guide_mode: mode,
    effective_guide: guide,
    trashed_guide: trashed,
  } = project;
  const defaultGuide = workspace?.guides.find(
    ({ id }) => id === workspace.active_guide_id,
  );
  const updated = guide?.updated_at ? listTime(guide.updated_at) : null;
  const source =
    mode === "inherit"
      ? "Uses Workspace default"
      : mode === "none"
        ? "Off for this Project"
        : "Selected for this Project";
  return (
    <>
      <SettingsRow
        className="project-instructions-guide"
        leading={
          <SettingsRowTile>
            <DesktopIcon name="BookOpenText" />
          </SettingsRowTile>
        }
        title={guide?.heading ?? "No guide"}
        description={
          <>
            {source}
            {updated && (
              <>
                {" "}
                · Updated <time dateTime={guide?.updated_at}>{updated}</time>
              </>
            )}
          </>
        }
        trailing={
          <>
            {guide && (
              <Button
                variant="ghost"
                size="sm"
                busy={busy}
                onClick={(event) => onOpen(guide, event.currentTarget)}
              >
                Open
              </Button>
            )}
            {!readOnly && (
              <DropdownMenu>
                <DropdownMenuTrigger asChild>
                  <Button
                    ref={changeButtonRef}
                    variant="outline"
                    data-open-fill="surface"
                    size="sm"
                    disabled={blocked || !workspace}
                    busy={busy}
                    aria-label="Change Workflow guide"
                  >
                    Change
                    <DesktopIcon
                      name="ChevronDown"
                      size={14}
                      data-icon="inline-end"
                    />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent
                  align="end"
                  className="w-64 max-w-(--radix-dropdown-menu-content-available-width)"
                >
                  <DropdownMenuRadioGroup
                    value={mode === "guide" ? (project.guide_id ?? "") : mode}
                    onValueChange={(value) =>
                      onChoose(
                        value === "inherit" || value === "none"
                          ? { mode: value }
                          : { mode: "guide", guide_id: value },
                      )
                    }
                  >
                    <DropdownMenuRadioItem
                      value="inherit"
                      textValue="Use Workspace default"
                    >
                      <Layers aria-hidden="true" />
                      <span className="flex min-w-0 flex-col">
                        <span>Use Workspace default</span>
                        <span className="truncate text-xs text-muted-foreground">
                          {defaultGuide?.heading ?? "No guide"}
                        </span>
                      </span>
                    </DropdownMenuRadioItem>
                    {workspace && workspace.guides.length > 0 && (
                      <>
                        <DropdownMenuSeparator />
                        {workspace.guides.map((saved) => (
                          <DropdownMenuRadioItem
                            key={saved.id}
                            value={saved.id}
                            textValue={saved.heading}
                          >
                            <BookOpenText aria-hidden="true" />
                            <span className="truncate">{saved.heading}</span>
                          </DropdownMenuRadioItem>
                        ))}
                      </>
                    )}
                    <DropdownMenuSeparator />
                    <DropdownMenuRadioItem value="none" textValue="No guide">
                      <X aria-hidden="true" />
                      <span className="flex min-w-0 flex-col">
                        <span>No guide</span>
                        <span className="text-xs text-muted-foreground">
                          Send no workflow guide for {project.project_name}
                        </span>
                      </span>
                    </DropdownMenuRadioItem>
                  </DropdownMenuRadioGroup>
                </DropdownMenuContent>
              </DropdownMenu>
            )}
          </>
        }
      />
      {trashed && (
        <SettingsListFooter
          actions={
            !readOnly && (
              <Button
                variant="ghost"
                size="compact"
                disabled={blocked}
                busy={busy}
                onClick={() => onRestore(trashed)}
              >
                Restore
              </Button>
            )
          }
        >
          “{trashed.heading}” was moved to Trash.
        </SettingsListFooter>
      )}
    </>
  );
}
