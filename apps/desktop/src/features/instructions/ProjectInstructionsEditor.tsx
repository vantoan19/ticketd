import { useContext, useRef, useState } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { MarkdownDocument } from "@/features/markdown/MarkdownDocument";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Skeleton } from "@/components/ui/skeleton";
import {
  documents,
  type Document,
  type DocumentSummary,
  type InstructionMode,
  type InstructionTopic,
} from "@/features/documents/api";
import { DocumentNavigation } from "@/features/documents/navigation";
import {
  SettingsList,
  SettingsListFooter,
  SettingsRow,
} from "@/features/settings/layout/SettingsList";
import { SettingsSection } from "@/features/settings/layout/SettingsSection";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import {
  instructions,
  useProjectInstructions,
  useWorkspaceInstructions,
  type ProjectWorkflowGuideChoice,
} from "./api";
import { InstructionsEditor } from "./InstructionsEditor";
import { ProjectGuideRow } from "./ProjectGuideRow";
import { ProjectTopicRow } from "./ProjectTopicRow";
import { useInstructionTrash } from "./use-instruction-trash";
import "./project-instructions.css";

type OpenInstruction = {
  document: Document;
  opener: HTMLButtonElement | null;
  topic?: InstructionTopic;
  newlyCreated?: boolean;
  readOnlyGuide?: boolean;
};

export function ProjectInstructionsEditor({
  projectId,
  inline = false,
  archived = false,
  onCaptureChange,
}: {
  projectId: string;
  inline?: boolean;
  archived?: boolean;
  onCaptureChange?: (open: boolean) => void;
}) {
  const read = useProjectInstructions(projectId);
  const project = read.value;
  const readOnly = archived || Boolean(project?.archived);
  const workspace = useWorkspaceInstructions(!readOnly);
  const wrote = useWrote();
  const { pendingId, setTrashed } = useInstructionTrash();
  const openDocument = useContext(DocumentNavigation);
  const blockedReason = editingBlockedReason(useWorkspaceState());
  const blocked = readOnly || !!blockedReason || !read.current;
  const running = useRef(false);
  const creating = useRef(new Map<InstructionTopic, string>());
  const changeGuideButton = useRef<HTMLButtonElement>(null);
  const topicActions = useRef(new Map<InstructionTopic, HTMLButtonElement>());
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<{
    failure: FailureDescription;
    retry: () => void;
  } | null>(null);
  const [editor, setEditor] = useState<OpenInstruction | null>(null);

  function showEditor(value: OpenInstruction | null) {
    setEditor(value);
    onCaptureChange?.(value !== null);
  }

  async function run(row: string, goal: string, action: () => Promise<void>) {
    if (running.current) return;
    running.current = true;
    setBusy(row);
    setError(null);
    try {
      await action();
    } catch (reason) {
      setError({
        failure: describeFailure(reason, goal),
        retry: () => void run(row, goal, action),
      });
    } finally {
      running.current = false;
      setBusy(null);
    }
  }

  function update(
    row: string,
    goal: string,
    write: (requestId: string) => Promise<unknown>,
  ) {
    if (blocked) return;
    const requestId = crypto.randomUUID();
    void run(row, goal, async () => {
      await write(requestId);
      await wrote();
    });
  }

  function chooseGuide(choice: ProjectWorkflowGuideChoice) {
    if (
      choice.mode === project?.guide_mode &&
      (choice.mode !== "guide" || choice.guide_id === project.guide_id) &&
      !project.trashed_guide
    )
      return;
    update("guide", "choose the Project’s Workflow guide", (requestId) =>
      instructions.chooseProjectGuide(projectId, choice, requestId),
    );
  }

  function changeMode(
    topic: InstructionTopic,
    documentId: string,
    mode: InstructionMode,
  ) {
    update(topic, "change how these instructions apply", (requestId) =>
      instructions.setProjectTopicMode(
        projectId,
        topic,
        documentId,
        mode,
        requestId,
      ),
    );
  }

  function openGuide(guide: DocumentSummary, opener: HTMLButtonElement) {
    void run("guide", "open the Workflow guide", async () => {
      const document = await documents.show(guide.id);
      if (document.trashed || document.role?.kind !== "workflow_guide") {
        await read.retry();
        return;
      }
      showEditor({ document, opener, readOnlyGuide: readOnly });
    });
  }

  function openTopic(
    topic: InstructionTopic,
    opener: HTMLButtonElement | null,
    id?: string,
  ) {
    if (readOnly) {
      if (id) openDocument?.(id);
      return;
    }
    if (!id && blocked) return;
    const requestId = creating.current.get(topic) ?? crypto.randomUUID();
    void run(
      topic,
      id ? "open the instructions" : "add the instructions",
      async () => {
        if (!id) creating.current.set(topic, requestId);
        const document = id
          ? await documents.show(id)
          : await instructions.createProjectTopic(projectId, topic, requestId);
        if (!id) creating.current.delete(topic);
        if (
          document.trashed ||
          document.role?.kind !== "instructions" ||
          document.role.topic !== topic ||
          document.project_id !== projectId
        ) {
          await read.retry();
          return;
        }
        showEditor({ document, opener, topic, newlyCreated: !id });
        if (!id) await wrote();
      },
    );
  }

  const feedback = error && (
    <FailureAlert
      size="compact"
      failure={error.failure}
      onRetry={error.retry}
    />
  );
  const guide = project && (
    <ProjectGuideRow
      project={project}
      workspace={workspace.value}
      readOnly={readOnly}
      blocked={blocked || !!workspace.failure}
      busy={
        busy === "guide" ||
        (pendingId !== null && pendingId === project.trashed_guide?.id)
      }
      changeButtonRef={changeGuideButton}
      onOpen={openGuide}
      onChoose={chooseGuide}
      onRestore={(document) => void setTrashed(document, false)}
    />
  );
  const visibleTopics =
    project?.topics.filter(({ document }) => !readOnly || document !== null) ??
    [];
  const missingTopicCount =
    (project?.topics.length ?? 0) - visibleTopics.length;
  const topics = (
    <>
      {visibleTopics.map((entry) => (
        <ProjectTopicRow
          key={entry.topic}
          entry={entry}
          readOnly={readOnly}
          blocked={blocked}
          busy={
            busy === entry.topic ||
            (pendingId !== null && pendingId === entry.document?.id)
          }
          actionRef={(button) => {
            if (button) topicActions.current.set(entry.topic, button);
            else topicActions.current.delete(entry.topic);
          }}
          onOpen={(button) =>
            openTopic(entry.topic, button, entry.document?.id)
          }
          onRestore={(document) => void setTrashed(document, false)}
          onMode={(mode) => {
            if (entry.document)
              changeMode(entry.topic, entry.document.id, mode);
          }}
        />
      ))}
      {missingTopicCount > 0 && (
        <SettingsListFooter>
          {visibleTopics.length === 0
            ? "No Project topic instructions."
            : missingTopicCount === 1
              ? "1 other topic has no Project instructions."
              : `${missingTopicCount} other topics have no Project instructions.`}
        </SettingsListFooter>
      )}
    </>
  );

  return (
    <div
      className="project-instructions-editor"
      data-inline={inline || undefined}
    >
      {read.failure && (
        <FailureAlert
          size="compact"
          failure={read.failure}
          onRetry={() => void read.retry()}
        />
      )}
      {workspace.failure && (
        <FailureAlert
          size="compact"
          failure={workspace.failure}
          onRetry={() => void workspace.retry()}
        />
      )}
      {!editor && feedback}
      {read.status === "loading" && (
        <SettingsList aria-busy="true" aria-label="Project instructions">
          <SettingsRow title={<Skeleton className="h-4 w-36" />} />
        </SettingsList>
      )}
      {project && (
        <>
          <SettingsSection
            title="Workflow guide"
            level={inline ? 4 : 2}
            caption={
              readOnly
                ? undefined
                : "Sent with the first message of each new Chat. Saved guides are shared."
            }
          >
            <SettingsList>{guide}</SettingsList>
          </SettingsSection>
          <SettingsSection
            title="Topic instructions"
            level={inline ? 4 : 2}
            caption={
              readOnly
                ? undefined
                : "Agents read these before the related work. Project rules win on conflict."
            }
          >
            <SettingsList>{topics}</SettingsList>
          </SettingsSection>
        </>
      )}
      {editor?.readOnlyGuide && project && (
        <DialogShell
          open
          title={
            editor.document.heading || editor.document.title || "Workflow guide"
          }
          description={`Workflow guide for ${project.project_name}`}
          primaryLabel={null}
          blockedReason={null}
          cancelLabel="Close"
          showClose={false}
          onSubmit={() => {}}
          onOpenChange={(open) => {
            if (!open) showEditor(null);
          }}
          resolveReturnFocus={() => editor.opener}
        >
          <div className="document-body">
            <MarkdownDocument source={editor.document.body} />
          </div>
        </DialogShell>
      )}
      {editor && project && !editor.readOnlyGuide && (
        <InstructionsEditor
          document={editor.document}
          activeGuideId={workspace.value?.active_guide_id ?? null}
          readOnlyReason={
            readOnly
              ? `${project.project_name} is archived. Reactivate this Project to edit its instructions.`
              : null
          }
          newlyCreated={editor.newlyCreated ?? false}
          onClose={() => showEditor(null)}
          resolveReturnFocus={() => {
            if (editor.opener?.isConnected) return editor.opener;
            return editor.topic
              ? (topicActions.current.get(editor.topic) ?? null)
              : changeGuideButton.current;
          }}
          feedback={feedback}
          {...(editor.topic && {
            projectTopic: {
              id: projectId,
              name: project.project_name,
              topic: editor.topic,
              mode:
                project.topics.find(({ topic }) => topic === editor.topic)
                  ?.instruction_mode ??
                editor.document.instruction_mode ??
                "append",
              disabled: blocked || busy !== null,
              onMode: (topic, mode) =>
                changeMode(topic, editor.document.id, mode),
            },
          })}
        />
      )}
    </div>
  );
}
