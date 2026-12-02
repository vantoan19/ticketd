import { ChevronDown, Plus } from "lucide-react";
import { Button } from "@/components/ui/button";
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
  inline,
  onOpen,
  onRestore,
  onMode,
}: {
  entry: ProjectInstructions["topics"][number];
  readOnly: boolean;
  blocked: boolean;
  busy: boolean;
  inline: boolean;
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
  const live = document && !trashed;
  const mode = entry.instruction_mode ?? "append";
  const modeCopy = instructionModeCopy(mode);
  const copy = topicCopy[topic];
  const description = live
    ? entry.first_line
    : trashed
      ? workspace_has_instructions
        ? "In Trash · Using Workspace instructions until restored."
        : "In Trash."
      : workspace_has_instructions
        ? !inline && workspace_first_line
          ? `Using Workspace instructions · “${workspace_first_line}”`
          : "Using Workspace instructions"
        : copy.when;
  return (
    <SettingsRow
      title={copy.label}
      description={description}
      {...(live && { onOpen, openLabel: `Open instructions for ${topic}` })}
      trailing={
        live ? (
          readOnly ? (
            <small className="text-xs text-muted-foreground">
              {modeCopy.state}
            </small>
          ) : (
            <DropdownMenu>
              <DropdownMenuTrigger asChild>
                <Button
                  variant="outline"
                  size="xs"
                  disabled={blocked}
                  busy={busy}
                  aria-label={`How ${copy.label} instructions apply: ${modeCopy.state}`}
                >
                  {modeCopy.state}
                  <ChevronDown data-icon="inline-end" aria-hidden />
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
                      <span className="flex flex-col">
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
          )
        ) : (
          !readOnly && (
            <Button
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
              {!trashed && <Plus data-icon="inline-start" aria-hidden />}
              {trashed ? "Restore" : "Add"}
            </Button>
          )
        )
      }
    />
  );
}
