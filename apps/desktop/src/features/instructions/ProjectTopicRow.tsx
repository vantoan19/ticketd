import { Plus, Replace } from "lucide-react";
import type { Ref } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import type {
  DocumentSummary,
  InstructionMode,
} from "@/features/documents/api";
import { SettingsRow } from "@/features/settings/layout/SettingsList";
import type { ProjectInstructions } from "./api";
import { instructionModeCopy, instructionModes } from "./mode-copy";
import { topicCopy } from "./topic-copy";

export function ProjectTopicRow({
  entry,
  readOnly,
  blocked,
  busy,
  actionRef,
  onOpen,
  onRestore,
  onMode,
}: {
  entry: ProjectInstructions["topics"][number];
  readOnly: boolean;
  blocked: boolean;
  busy: boolean;
  actionRef: Ref<HTMLButtonElement>;
  onOpen: (button: HTMLButtonElement | null) => void;
  onRestore: (document: DocumentSummary) => void;
  onMode: (mode: InstructionMode) => void;
}) {
  const {
    topic,
    document,
    trashed,
    workspace_has_instructions,
    workspace_first_line,
  } = entry;
  const live = document !== null && !trashed;
  const mode = entry.instruction_mode ?? "append";
  const modeCopy = instructionModeCopy(mode);
  const { label } = topicCopy[topic];
  const state = trashed
    ? workspace_has_instructions
      ? "In Trash · Uses Workspace until restored"
      : "In Trash"
    : live
      ? modeCopy.state
      : workspace_has_instructions
        ? "Uses Workspace"
        : "No instructions";
  const preview = live
    ? entry.first_line || "No text yet"
    : !trashed && workspace_has_instructions
      ? workspace_first_line
      : undefined;
  const canOpen = live || (readOnly && document !== null);
  const openText = readOnly ? "Open" : "Edit";
  return (
    <SettingsRow
      className="project-instructions-topic"
      title={
        <div className="project-topic-title">
          <span>{label}</span>
          {live && !readOnly ? (
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  variant="ghost"
                  size="compact-caption"
                  disabled={blocked}
                  busy={busy}
                  aria-label={`How ${label} instructions apply: ${modeCopy.state}`}
                >
                  {modeCopy.state}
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
                  value={mode}
                  onValueChange={(value) =>
                    onMode(value === "replace" ? "replace" : "append")
                  }
                >
                  {instructionModes.map(({ value, label, description }) => (
                    <DropdownMenuRadioItem
                      key={value}
                      value={value}
                      textValue={label}
                    >
                      {value === "replace" ? (
                        <Replace aria-hidden="true" />
                      ) : (
                        <Plus aria-hidden="true" />
                      )}
                      <span className="flex min-w-0 flex-col">
                        <span>{label}</span>
                        <span className="text-xs text-muted-foreground">
                          {description}
                        </span>
                      </span>
                    </DropdownMenuRadioItem>
                  ))}
                </DropdownMenuRadioGroup>
              </DropdownMenuContent>
            </DropdownMenu>
          ) : (
            <span className="project-topic-state">{state}</span>
          )}
        </div>
      }
      description={
        readOnly && trashed && document ? (
          <>{modeCopy.state} when restored</>
        ) : (
          preview
        )
      }
      {...(canOpen && {
        onOpen,
        openLabel: `${openText} instructions for ${topic}`,
        openText,
        openButtonRef: actionRef,
      })}
      trailing={
        !canOpen &&
        !readOnly && (
          <Button
            ref={actionRef}
            variant="ghost"
            size="sm"
            aria-label={`${trashed ? "Restore" : "Add"} instructions for ${topic}`}
            disabled={blocked}
            busy={busy}
            onClick={(event) =>
              trashed && document
                ? onRestore(document)
                : onOpen(event.currentTarget)
            }
          >
            {!trashed && (
              <DesktopIcon name="Plus" size={14} data-icon="inline-start" />
            )}
            {trashed ? "Restore" : "Add"}
          </Button>
        )
      }
    />
  );
}
