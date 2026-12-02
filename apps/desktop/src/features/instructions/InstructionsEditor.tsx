import {
  BookOpenText,
  CircleCheck,
  CircleMinus,
  Copy,
  FileText,
  MoreHorizontal,
  Trash2,
} from "lucide-react";
import {
  useContext,
  useRef,
  useState,
  type ComponentProps,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { StatusDot } from "@/components/ui/status-dot";
import {
  DocumentEditor,
  type ModalCaptureAfterSave,
} from "@/features/documents/DocumentEditor";
import type {
  Document,
  InstructionMode,
  InstructionTopic,
} from "@/features/documents/api";
import {
  DocumentNavigation,
  PlanNavigation,
} from "@/features/documents/navigation";
import { TicketNavigation } from "@/features/tickets/navigation";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { editingBlockedReason, useWorkspaceState } from "@/lib/workspace-state";
import { useWrote } from "@/lib/workspace-reads";
import { instructions } from "./api";
import { ProjectTopicSummary } from "./ProjectTopicSummary";
import { topicCopy } from "./topic-copy";
import { useInstructionTrash } from "./use-instruction-trash";

type Capture = NonNullable<
  ComponentProps<typeof DocumentEditor>["modalCapture"]
>;

/** Edits a saved workflow guide or topic Document in Capture from any view. */
export function InstructionsEditor({
  document: original,
  activeGuideId,
  newlyCreated,
  metadata,
  projectTopic,
  feedback,
  readOnlyReason = null,
  onClose,
  resolveReturnFocus,
}: {
  document: Document;
  activeGuideId?: string | null;
  newlyCreated?: boolean;
  /** Topic timing below the title. */
  metadata?: ReactNode;
  projectTopic?: {
    id: string;
    name: string;
    topic: InstructionTopic;
    mode: InstructionMode;
    disabled: boolean;
    onMode: (topic: InstructionTopic, mode: InstructionMode) => void;
  };
  feedback?: ReactNode;
  readOnlyReason?: string | null;
  onClose: () => void;
  resolveReturnFocus?: Capture["resolveReturnFocus"];
}) {
  const openDocument = useContext(DocumentNavigation);
  const openPlan = useContext(PlanNavigation);
  const openTicket = useContext(TicketNavigation);
  const wrote = useWrote();
  const { pendingId: trashPendingId, setTrashed } = useInstructionTrash();
  const workspaceBlockedReason = editingBlockedReason(useWorkspaceState());
  const blockedReason = readOnlyReason ?? workspaceBlockedReason;
  const running = useRef(false);
  const useButton = useRef<HTMLButtonElement>(null);
  const menuButton = useRef<HTMLButtonElement>(null);
  const destination = useRef<string | null>(null);
  const [closeRequest, setCloseRequest] = useState(0);
  const [copy, setCopy] = useState<Document | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<{
    failure: FailureDescription;
    retry: () => void;
  } | null>(null);
  const document = copy ?? original;
  const isTopic = document.role?.kind === "instructions";
  const active = activeGuideId === document.id;
  const choiceLabel = active ? "Stop using this guide" : "Use this guide";
  const ChoiceIcon = active ? CircleMinus : CircleCheck;
  const projectPlaceholder =
    projectTopic &&
    `Add instructions for ${projectTopic.name}. ${
      projectTopic.mode === "replace"
        ? `These are used instead of Workspace’s ${topicCopy[projectTopic.topic].label} instructions.`
        : `These are shown after Workspace’s ${topicCopy[projectTopic.topic].label} instructions and take precedence on conflict.`
    }`;

  async function run(goal: string, action: () => Promise<void>) {
    if (running.current || blockedReason) return;
    running.current = true;
    setBusy(true);
    setError(null);
    try {
      await action();
      await wrote();
    } catch (reason) {
      setError({
        failure: describeFailure(reason, goal),
        retry: () => void run(goal, action),
      });
    } finally {
      running.current = false;
      setBusy(false);
    }
  }

  function choose(id: string, stop = false) {
    const requestId = crypto.randomUUID();
    void run(
      stop ? "stop using this workflow guide" : "use this workflow guide",
      async () => {
        if (stop) await instructions.stopGuide(id, requestId);
        else await instructions.chooseGuide(id, requestId);
        if (window.document.activeElement === useButton.current)
          menuButton.current?.focus();
      },
    );
  }

  function duplicate(id: string) {
    const requestId = crypto.randomUUID();
    void run("duplicate the workflow guide", async () => {
      setCopy(await instructions.duplicateGuide(id, requestId));
    });
  }

  function actions(afterSave: ModalCaptureAfterSave) {
    const showInDocuments =
      openDocument && !readOnlyReason
        ? () =>
            afterSave((saved) => {
              destination.current = saved.id;
              setCloseRequest((request) => request + 1);
            })
        : undefined;
    return (
      <DropdownMenu modal={false}>
        <DropdownMenuTrigger asChild>
          <IconButton
            ref={menuButton}
            type="button"
            label={isTopic ? "Instructions actions" : "Workflow guide actions"}
            busy={busy || trashPendingId !== null}
          >
            <MoreHorizontal aria-hidden />
          </IconButton>
        </DropdownMenuTrigger>
        <DropdownMenuContent
          align="end"
          className="w-55 max-w-(--radix-dropdown-menu-content-available-width)"
        >
          <DropdownMenuGroup>
            {!isTopic && (
              <>
                <DropdownMenuItem
                  disabled={!!blockedReason}
                  reason={blockedReason}
                  onSelect={() =>
                    afterSave((saved) => choose(saved.id, active))
                  }
                >
                  <ChoiceIcon aria-hidden />
                  {choiceLabel}
                </DropdownMenuItem>
                <DropdownMenuItem
                  disabled={!!blockedReason}
                  reason={blockedReason}
                  onSelect={() => afterSave((saved) => duplicate(saved.id))}
                >
                  <Copy aria-hidden />
                  Duplicate
                </DropdownMenuItem>
              </>
            )}
            {showInDocuments && (
              <DropdownMenuItem onSelect={showInDocuments}>
                <FileText aria-hidden />
                Open in Documents
              </DropdownMenuItem>
            )}
          </DropdownMenuGroup>
          {(!isTopic || showInDocuments) && <DropdownMenuSeparator />}
          <DropdownMenuGroup>
            <DropdownMenuItem
              variant="destructive"
              disabled={!!blockedReason || trashPendingId !== null}
              reason={blockedReason}
              onSelect={() =>
                afterSave((saved) => {
                  void setTrashed(
                    {
                      id: saved.id,
                      heading:
                        saved.title ??
                        saved.heading ??
                        (isTopic ? "Instructions" : "Workflow guide"),
                      role: saved.role,
                    },
                    true,
                    {
                      onSettled: () =>
                        setCloseRequest((request) => request + 1),
                    },
                  );
                })
              }
            >
              <Trash2 aria-hidden />
              Move to Trash
            </DropdownMenuItem>
          </DropdownMenuGroup>
        </DropdownMenuContent>
      </DropdownMenu>
    );
  }

  return (
    <DocumentEditor
      key={document.id}
      initial={document}
      closeRequest={closeRequest}
      readOnlyReason={readOnlyReason}
      onClose={() => {
        const target = destination.current;
        onClose();
        if (target) openDocument?.(target);
      }}
      onSaved={() => void wrote()}
      {...(openDocument && { onOpenDocument: openDocument })}
      {...(openPlan && { onOpenPlan: openPlan })}
      {...(openTicket && { onOpenTicket: openTicket })}
      modalCapture={{
        title: isTopic ? "Instructions" : "Workflow guide",
        icon: BookOpenText,
        readOnlyTitle: isTopic,
        ...(newlyCreated && !copy && { newlyCreated }),
        headerActions: actions,
        ...(resolveReturnFocus && { resolveReturnFocus }),
        ...(projectPlaceholder && { placeholder: projectPlaceholder }),
        metadata:
          metadata ??
          (projectTopic
            ? (afterSave) => (
                <ProjectTopicSummary
                  projectId={projectTopic.id}
                  name={projectTopic.name}
                  topic={projectTopic.topic}
                  mode={projectTopic.mode}
                  disabled={projectTopic.disabled || !!blockedReason}
                  onChange={(mode) =>
                    afterSave(() =>
                      projectTopic.onMode(projectTopic.topic, mode),
                    )
                  }
                />
              )
            : undefined) ??
          (!isTopic &&
            (active ? (
              <span className="document-meta-part">
                <StatusDot tone="positive" size={6} />
                Active workflow guide
              </span>
            ) : (
              (afterSave) => (
                <span className="document-meta-part">
                  Workflow guide
                  <span className="text-(--disabled-foreground)" aria-hidden>
                    ·
                  </span>
                  <Button
                    ref={useButton}
                    type="button"
                    variant="link"
                    size="inline"
                    disabled={!!blockedReason}
                    title={blockedReason ?? undefined}
                    busy={busy || trashPendingId !== null}
                    onClick={() => afterSave((saved) => choose(saved.id))}
                  >
                    Use this guide
                  </Button>
                </span>
              )
            ))),
        feedback:
          feedback ??
          (error && (
            <FailureAlert
              failure={error.failure}
              onRetry={error.retry}
              size="compact"
            />
          )),
      }}
    />
  );
}
