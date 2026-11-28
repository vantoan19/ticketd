import { Plus, Trash2 } from "lucide-react";
import { useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Skeleton } from "@/components/ui/skeleton";
import {
  documents,
  instructionTopicSchema,
  type Document,
  type InstructionTopic,
} from "@/features/documents/api";
import {
  SettingsList,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWrote, type ReadState } from "@/lib/workspace-reads";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { instructions, type WorkspaceInstructions } from "./api";
import { InstructionsEditor } from "./InstructionsEditor";
import { useInstructionTrash } from "./use-instruction-trash";

const topicCopy = {
  tickets: {
    label: "Tickets",
    when: "When agents create or change a ticket",
    before: "ticket work",
  },
  updates: {
    label: "Updates",
    when: "When agents post an update to a ticket’s Activity",
    before: "posting an update",
  },
  documents: {
    label: "Documents",
    when: "When agents write a Document",
    before: "writing a Document",
  },
  files: {
    label: "Files",
    when: "When agents attach files to tickets or Documents",
    before: "attaching files",
  },
  evidence: {
    label: "Evidence",
    when: "When agents record branches, pull requests and checks",
    before: "recording evidence",
  },
  plans: {
    label: "Plans",
    when: "When agents break work into a Plan",
    before: "planning",
  },
} satisfies Record<
  InstructionTopic,
  { label: string; when: string; before: string }
>;

export function TopicInstructionsSection({
  instructions: read,
}: {
  instructions: ReadState<WorkspaceInstructions>;
}) {
  const { value } = read;
  const wrote = useWrote();
  const blockedReason = editingBlockedReason(useWorkspaceState());
  const { pendingId: trashPendingId, setTrashed } = useInstructionTrash();
  const creatingRequests = useRef(new Map<InstructionTopic, string>());
  const opening = useRef(false);
  const rowButtons = useRef(new Map<InstructionTopic, HTMLButtonElement>());
  const [busyTopic, setBusyTopic] = useState<InstructionTopic | null>(null);
  const [error, setError] = useState<{
    failure: FailureDescription;
    retry: () => void;
  } | null>(null);
  const [editor, setEditor] = useState<{
    document: Document;
    topic: InstructionTopic;
    newlyCreated: boolean;
  } | null>(null);

  async function open(topic: InstructionTopic, id?: string) {
    if (opening.current) return;
    const creating = id === undefined;
    if (creating && (blockedReason || read.failure)) return;
    opening.current = true;
    setBusyTopic(topic);
    setError(null);
    try {
      let document: Document;
      if (creating) {
        const requestId =
          creatingRequests.current.get(topic) ?? crypto.randomUUID();
        creatingRequests.current.set(topic, requestId);
        document = await instructions.createTopic(topic, requestId);
        creatingRequests.current.delete(topic);
      } else {
        document = await documents.show(id);
      }
      // A synced change can move the Document to Trash or claim the topic
      // after the row was read. Re-read the row before offering its actions.
      if (
        document.trashed ||
        document.role?.kind !== "instructions" ||
        document.role.topic !== topic
      ) {
        await read.retry();
        return;
      }
      setEditor({ document, topic, newlyCreated: creating });
      if (creating) await wrote();
    } catch (reason) {
      setError({
        failure: describeFailure(
          reason,
          creating ? "add the instructions" : "open the instructions",
        ),
        retry: () => void open(topic, id),
      });
    } finally {
      opening.current = false;
      setBusyTopic(null);
    }
  }

  return (
    <SettingsSection
      title="For specific work"
      caption="Agents read these right before that kind of work, so they always get the latest."
    >
      {error && (
        <FailureAlert
          size="compact"
          failure={error.failure}
          onRetry={error.retry}
        />
      )}
      {read.status === "loading" && (
        <SettingsList aria-busy="true" aria-label="Instructions by topic">
          {instructionTopicSchema.options.map((topic) => (
            <SettingsRow
              key={topic}
              title={<Skeleton className="h-4 w-36" />}
            />
          ))}
        </SettingsList>
      )}
      {value && (
        <SettingsList role="list" aria-label="Instructions by topic">
          {instructionTopicSchema.options.map((topic) => {
            const entry = value.topics.find((row) => row.topic === topic);
            const copy = topicCopy[topic];
            const buttonRef = (button: HTMLButtonElement | null) => {
              if (button) rowButtons.current.set(topic, button);
              else rowButtons.current.delete(topic);
            };
            if (entry && !entry.trashed)
              return (
                <SettingsRow
                  key={topic}
                  role="listitem"
                  title={copy.label}
                  description={entry.first_line}
                  onOpen={() => void open(topic, entry.document.id)}
                  openLabel={`Open instructions for ${topic}`}
                  openButtonRef={buttonRef}
                />
              );
            return (
              <SettingsRow
                key={topic}
                role="listitem"
                title={copy.label}
                description={entry ? "In Trash." : copy.when}
                trailing={
                  <Button
                    ref={buttonRef}
                    type="button"
                    variant="ghost"
                    size="sm"
                    aria-label={`${entry ? "Restore" : "Add"} instructions for ${topic}`}
                    busy={
                      entry
                        ? trashPendingId === entry.document.id
                        : busyTopic === topic
                    }
                    disabled={blockedReason !== null || read.failure !== null}
                    title={blockedReason ?? undefined}
                    onClick={() =>
                      entry
                        ? void setTrashed(entry.document, false)
                        : void open(topic)
                    }
                  >
                    {!entry && (
                      <Plus data-icon="inline-start" aria-hidden="true" />
                    )}
                    {entry ? "Restore" : "Add"}
                  </Button>
                }
              />
            );
          })}
        </SettingsList>
      )}
      {editor && (
        <InstructionsEditor
          document={editor.document}
          newlyCreated={editor.newlyCreated}
          metadata={`Agents read these right before ${topicCopy[editor.topic].before}.`}
          menuActions={(afterSave) => (
            <DropdownMenuItem
              variant="destructive"
              disabled={blockedReason !== null || trashPendingId !== null}
              reason={blockedReason}
              onSelect={() =>
                afterSave((saved) => {
                  void setTrashed(
                    {
                      id: saved.id,
                      heading: saved.title ?? saved.heading ?? "Instructions",
                    },
                    true,
                    {
                      onSettled: () =>
                        setEditor((current) =>
                          current === editor ? null : current,
                        ),
                    },
                  );
                })
              }
            >
              <Trash2 aria-hidden="true" />
              Move to Trash
            </DropdownMenuItem>
          )}
          onClose={() => setEditor(null)}
          resolveReturnFocus={() =>
            rowButtons.current.get(editor.topic) ?? null
          }
        />
      )}
    </SettingsSection>
  );
}
