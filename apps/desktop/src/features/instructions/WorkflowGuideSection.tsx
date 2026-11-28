import { BookOpenText } from "lucide-react";
import { useRef, useState } from "react";
import { Button } from "@/components/ui/button";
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

export function WorkflowGuideSection({
  instructions: read,
}: {
  instructions: ReadState<WorkspaceInstructions>;
}) {
  const wrote = useWrote();
  const blockedReason = editingBlockedReason(useWorkspaceState());
  const requestId = useRef<string | null>(null);
  const running = useRef(false);
  const openButton = useRef<HTMLButtonElement>(null);
  const writeButton = useRef<HTMLButtonElement>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{
    failure: FailureDescription;
    retry: () => void;
  } | null>(null);
  const [editor, setEditor] = useState<{
    document: Document;
    newlyCreated: boolean;
  } | null>(null);
  const { value } = read;
  const active = value?.guides.find(
    (guide) => guide.id === value.active_guide_id,
  );
  const updated = active?.updated_at ? listTime(active.updated_at) : null;
  const empty = value?.guides.length === 0 && !value.trashed_guide;

  async function open(id?: string) {
    if (running.current) return;
    const creating = id === undefined;
    if (creating && (blockedReason || read.failure)) return;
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
      setEditor({ document, newlyCreated: creating });
      // Re-read the chosen ID. The first live guide is selected atomically in the core.
      if (creating) await wrote();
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

  return (
    <SettingsSection
      title="Workflow guide"
      caption="How work moves: your ticket types, tags and reporting. Sent with the first message of every new Chat."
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
            description={
              updated ? (
                <>
                  Updated <time dateTime={active?.updated_at}>{updated}</time>
                </>
              ) : empty ? (
                "Write down your ticket types, tags and how agents should report their work."
              ) : undefined
            }
            trailing={
              active ? (
                <Button
                  ref={openButton}
                  type="button"
                  variant="outline"
                  size="sm"
                  busy={busy}
                  onClick={() => void open(active.id)}
                >
                  Open
                </Button>
              ) : empty ? (
                <Button
                  ref={writeButton}
                  type="button"
                  variant="outline"
                  size="sm"
                  busy={busy}
                  disabled={blockedReason !== null || read.failure !== null}
                  title={blockedReason ?? undefined}
                  onClick={() => void open()}
                >
                  Write a guide
                </Button>
              ) : undefined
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
          resolveReturnFocus={() => openButton.current ?? writeButton.current}
        />
      )}
    </SettingsSection>
  );
}
