import { BookOpenText, ChevronDown, Plus } from "lucide-react";
import { useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Skeleton } from "@/components/ui/skeleton";
import { documents, type Document } from "@/features/documents/api";
import {
  SettingsList,
  SettingsRow,
  SettingsRowTile,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { listTime } from "@/lib/format";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { useWrote, type ReadState } from "@/lib/workspace-reads";
import { instructions, type WorkspaceInstructions } from "./api";
import { InstructionsEditor } from "./InstructionsEditor";
import { useInstructionTrash } from "./use-instruction-trash";

export function WorkflowGuideSection({
  instructions: read,
}: {
  instructions: ReadState<WorkspaceInstructions>;
}) {
  const wrote = useWrote();
  const { pendingId: trashPendingId, setTrashed } = useInstructionTrash();
  const blockedReason = editingBlockedReason(useWorkspaceState());
  const requestId = useRef<string | null>(null);
  const running = useRef(false);
  const openButton = useRef<HTMLButtonElement>(null);
  const writeButton = useRef<HTMLButtonElement>(null);
  const newGuideButton = useRef<HTMLButtonElement>(null);
  const chooseButton = useRef<HTMLButtonElement>(null);
  const restoreButton = useRef<HTMLButtonElement>(null);
  const checkedChoice = useRef<HTMLDivElement>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{
    failure: FailureDescription;
    retry: () => void;
  } | null>(null);
  const [editor, setEditor] = useState<{
    document: Document;
    newlyCreated: boolean;
    opener: HTMLButtonElement | null;
  } | null>(null);
  const { value } = read;
  const active = value?.guides.find(
    (guide) => guide.id === value.active_guide_id,
  );
  const updated = active?.updated_at ? listTime(active.updated_at) : null;
  const hasGuides = !!value?.guides.length;
  const trashed = value?.trashed_guide;
  const empty = value && !hasGuides && !trashed;
  const writeBlocked = blockedReason !== null || read.failure !== null;

  async function open(id?: string) {
    if (running.current) return;
    const creating = id === undefined;
    if (creating && writeBlocked) return;
    const opener = creating
      ? (writeButton.current ?? newGuideButton.current)
      : openButton.current;
    running.current = true;
    setBusy(true);
    setError(null);
    try {
      const document =
        id === undefined
          ? await instructions.createGuide(
              (requestId.current ??= crypto.randomUUID()),
            )
          : await documents.show(id);
      if (creating) requestId.current = null;
      if (document.trashed) {
        await read.retry();
        return;
      }
      // Re-read the chosen ID. The first live guide is selected atomically in the core.
      if (creating) await wrote();
      setEditor({ document, newlyCreated: creating, opener });
    } catch (reason) {
      setError({
        failure: describeFailure(
          reason,
          creating ? "write a guide" : "open the guide",
        ),
        retry: () => void open(id),
      });
    } finally {
      running.current = false;
      setBusy(false);
    }
  }

  async function choose(id: string | null, attemptId = crypto.randomUUID()) {
    if (running.current || writeBlocked || id === value?.active_guide_id)
      return;
    running.current = true;
    setBusy(true);
    setError(null);
    try {
      await instructions.chooseGuide(id, attemptId);
      await wrote();
    } catch (reason) {
      setError({
        failure: describeFailure(reason, "choose the workflow guide"),
        retry: () => void choose(id, attemptId),
      });
    } finally {
      running.current = false;
      setBusy(false);
    }
  }

  const description = updated ? (
    <>
      Updated <time dateTime={active?.updated_at}>{updated}</time>
    </>
  ) : trashed ? (
    `${trashed.heading} was moved to Trash.`
  ) : empty ? (
    "Write down your ticket types, tags and how agents should report their work."
  ) : !active ? (
    "Agents follow your requests and their usual rules."
  ) : undefined;

  return (
    <SettingsSection
      title="Workflow guide"
      caption="How work moves: your ticket types, tags and reporting. Sent with the first message of every new Chat."
      actions={
        hasGuides && (
          <Button
            ref={newGuideButton}
            type="button"
            variant="ghost"
            size="sm"
            busy={busy}
            disabled={writeBlocked}
            title={blockedReason ?? undefined}
            onClick={() => void open()}
          >
            <Plus data-icon="inline-start" aria-hidden />
            New guide
          </Button>
        )
      }
    >
      {read.failure && (
        <FailureAlert
          failure={read.failure}
          size="compact"
          onRetry={() => void read.retry()}
        />
      )}
      {error && (
        <FailureAlert
          size="compact"
          failure={error.failure}
          onRetry={error.retry}
        />
      )}
      {read.status === "loading" && (
        <SettingsList aria-busy="true" aria-label="Workflow guide">
          <SettingsRow title={<Skeleton className="h-4 w-36" />} />
        </SettingsList>
      )}
      {value && (
        <SettingsList>
          <SettingsRow
            leading={
              <SettingsRowTile>
                <BookOpenText aria-hidden="true" />
              </SettingsRowTile>
            }
            title={
              active?.heading ?? (empty ? "No workflow guide yet" : "No guide")
            }
            description={description}
            trailing={
              empty ? (
                <Button
                  ref={writeButton}
                  type="button"
                  variant="outline"
                  size="sm"
                  busy={busy}
                  disabled={writeBlocked}
                  title={blockedReason ?? undefined}
                  onClick={() => void open()}
                >
                  Write a guide
                </Button>
              ) : (
                <>
                  {active && (
                    <Button
                      ref={openButton}
                      type="button"
                      variant="ghost"
                      size="sm"
                      busy={busy}
                      onClick={() => void open(active.id)}
                    >
                      Open
                    </Button>
                  )}
                  {trashed && (
                    <Button
                      ref={restoreButton}
                      type="button"
                      variant="ghost"
                      size="sm"
                      busy={trashPendingId === trashed.id}
                      disabled={writeBlocked}
                      title={blockedReason ?? undefined}
                      onClick={() => void setTrashed(trashed, false)}
                    >
                      Restore
                    </Button>
                  )}
                  {hasGuides && (
                    <DropdownMenu>
                      <DropdownMenuTrigger asChild>
                        <Button
                          ref={chooseButton}
                          type="button"
                          variant="outline"
                          size="sm"
                          busy={busy}
                          disabled={writeBlocked}
                          title={blockedReason ?? undefined}
                        >
                          {active ? "Change" : "Choose"}
                          <ChevronDown data-icon="inline-end" aria-hidden />
                        </Button>
                      </DropdownMenuTrigger>
                      <DropdownMenuContent
                        align="end"
                        className="w-55 max-w-(--radix-dropdown-menu-content-available-width)"
                        onOpenAutoFocus={(event) => {
                          if (!checkedChoice.current) return;
                          event.preventDefault();
                          checkedChoice.current.focus();
                        }}
                      >
                        <DropdownMenuRadioGroup
                          value={value.active_guide_id ?? ""}
                          onValueChange={(id) => void choose(id || null)}
                        >
                          {value.guides.map((guide) => (
                            <DropdownMenuRadioItem
                              key={guide.id}
                              value={guide.id}
                              ref={
                                guide.id === active?.id ? checkedChoice : null
                              }
                              textValue={guide.heading}
                            >
                              <span className="truncate">{guide.heading}</span>
                            </DropdownMenuRadioItem>
                          ))}
                          <DropdownMenuSeparator />
                          <DropdownMenuRadioItem
                            value=""
                            ref={!active ? checkedChoice : null}
                          >
                            No guide
                          </DropdownMenuRadioItem>
                        </DropdownMenuRadioGroup>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  )}
                </>
              )
            }
          />
        </SettingsList>
      )}
      {editor && (
        <InstructionsEditor
          document={editor.document}
          activeGuideId={value?.active_guide_id ?? null}
          newlyCreated={editor.newlyCreated}
          onClose={() => setEditor(null)}
          resolveReturnFocus={() =>
            editor.opener?.isConnected
              ? editor.opener
              : (openButton.current ??
                chooseButton.current ??
                writeButton.current ??
                restoreButton.current)
          }
        />
      )}
    </SettingsSection>
  );
}
