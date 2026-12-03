import { BookOpenText, ChevronDown } from "lucide-react";
import { Button } from "@/components/ui/button";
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
  inline,
  onOpen,
  onChoose,
  onRestore,
}: {
  project: ProjectInstructions;
  workspace: WorkspaceInstructions | undefined;
  readOnly: boolean;
  blocked: boolean;
  busy: boolean;
  inline: boolean;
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
    mode === "inherit" ? "Using Workspace default" : "Project override";
  const detail = trashed
    ? "Selected guide is in Trash."
    : mode === "none"
      ? defaultGuide
        ? "Project override · Workspace default won’t be sent."
        : source
      : [source, updated && `Updated ${updated}`].filter(Boolean).join(" · ");
  return (
    <>
      <SettingsRow
        className="project-instructions-guide"
        leading={
          !inline && (
            <SettingsRowTile>
              <BookOpenText aria-hidden />
            </SettingsRowTile>
          )
        }
        title={guide?.heading ?? "No guide"}
        description={inline ? `Workflow guide · ${detail}` : detail}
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
                    variant="outline"
                    data-open-fill="surface"
                    size="sm"
                    disabled={blocked || !workspace}
                    busy={busy}
                    aria-label="Change Workflow guide"
                  >
                    Change
                    <ChevronDown data-icon="inline-end" aria-hidden />
                  </Button>
                </DropdownMenuTrigger>
                <DropdownMenuContent
                  align="end"
                  className="w-55 max-w-(--radix-dropdown-menu-content-available-width)"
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
                            <span className="truncate">{saved.heading}</span>
                          </DropdownMenuRadioItem>
                        ))}
                      </>
                    )}
                    <DropdownMenuSeparator />
                    <DropdownMenuRadioItem value="none" textValue="No guide">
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
                size="sm"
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
