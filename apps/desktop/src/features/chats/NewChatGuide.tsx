import { useContext, useRef, useState, type RefObject } from "react";
import { BookOpenText } from "@/features/chats/icons";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverBody,
  PopoverContent,
  PopoverFooter,
  PopoverTrigger,
} from "@/components/ui/popover";
import { preserveNewerFocus } from "@/components/ui/use-focus-return";
import { ChatGuideEditor } from "@/features/chats/ChatGuideEditor";
import { useOpenChatGuide } from "@/features/chats/use-open-chat-guide";
import type { Document } from "@/features/documents/api";
import {
  useChatWorkflowGuidePreview,
  type ChatWorkflowGuidePreview,
  type ChatWorkflowGuideScope,
} from "@/features/instructions/api";
import { ProjectIcon } from "@/features/projects/ProjectIcon";
import { SettingsNavigation } from "@/lib/settings-navigation";

/** The guide the draft Chat would send with its first message. */
export function NewChatGuide({
  input,
  scope,
}: {
  input: RefObject<HTMLTextAreaElement | null>;
  scope: ChatWorkflowGuideScope;
}) {
  const { value } = useChatWorkflowGuidePreview(scope);
  const visible =
    value &&
    (value.guide ||
      (value.source.kind === "project_none" && value.workspace_guide_title));
  const [editor, setEditor] = useState<Document | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);

  return (
    <>
      {visible && (
        <GuidePopover
          key={JSON.stringify([
            value.guide?.id,
            value.source.kind,
            value.project?.id,
            value.project?.matched_by,
          ])}
          preview={value}
          trigger={trigger}
          onEdit={setEditor}
          resolveReturnFocus={() => trigger.current ?? input.current}
        />
      )}
      {editor && (
        <ChatGuideEditor
          document={editor}
          onClose={() => setEditor(null)}
          resolveReturnFocus={() => trigger.current ?? input.current}
        />
      )}
    </>
  );
}

function GuidePopover({
  preview,
  trigger,
  onEdit,
  resolveReturnFocus,
}: {
  preview: ChatWorkflowGuidePreview;
  trigger: RefObject<HTMLButtonElement | null>;
  onEdit: (document: Document) => void;
  resolveReturnFocus: () => HTMLElement | null;
}) {
  const {
    guide,
    source,
    project,
    workspace_guide_title: defaultTitle,
  } = preview;
  const override = source.kind !== "workspace";
  const projectName = override ? source.project_name : undefined;
  const projectId = override ? source.project_id : undefined;
  const matchedBy =
    project &&
    {
      worktree: "worktree",
      folder: "folder",
      linked_project: "linked Project",
    }[project.matched_by];
  const openSettings = useContext(SettingsNavigation);
  const [open, setOpen] = useState(false);
  const leavingForEditor = useRef(false);
  const opener = useRef<HTMLButtonElement | null>(null);
  const { openGuide, cancel, loading, failure } = useOpenChatGuide(
    (document) => {
      leavingForEditor.current = true;
      onEdit(document);
      setOpen(false);
    },
  );
  const settingsAction = openSettings && (
    <Button
      type="button"
      variant={guide ? "ghost" : "default"}
      size="compact"
      onClick={() => {
        cancel();
        setOpen(false);
        if (projectId) openSettings("instructions", { projectId });
        else openSettings("instructions");
      }}
    >
      {projectId ? "Project instructions" : "Open Instructions"}
    </Button>
  );

  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        if (next) opener.current = trigger.current;
        else cancel();
        leavingForEditor.current = false;
        setOpen(next);
      }}
    >
      <PopoverTrigger asChild>
        <Button
          variant="ghost"
          size="xs"
          className="min-w-0 max-w-full"
          ref={trigger}
        >
          <BookOpenText data-icon="inline-start" aria-hidden />
          <span className="truncate">
            Guide: {guide?.title ?? "None"}
            {projectName && ` · ${projectName}`}
          </span>
        </Button>
      </PopoverTrigger>
      <PopoverContent
        aria-label="Workflow guide"
        align="start"
        variant="form-footer"
        className="chat-guide-popover w-80 max-w-(--radix-popover-content-available-width)"
        tabIndex={-1}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          (event.currentTarget as HTMLElement | null)?.focus();
        }}
        onCloseAutoFocus={(event) => {
          if (leavingForEditor.current) {
            event.preventDefault();
          } else if (
            !opener.current?.isConnected &&
            !preserveNewerFocus(event)
          ) {
            event.preventDefault();
            resolveReturnFocus()?.focus({ preventScroll: true });
          }
        }}
      >
        <PopoverBody>
          <section aria-label="Workflow guide">
            <div className="chat-pop-title chat-guide-title">
              <span className="wrap-anywhere">
                {guide?.title ?? "No workflow guide"}
              </span>
            </div>
            <p className="chat-guide-note mt-2 flex items-center gap-2 text-muted-foreground">
              {projectId && projectName && (
                <ProjectIcon
                  project={{ id: projectId, title: projectName }}
                  size={16}
                />
              )}
              <span className="wrap-anywhere">
                {override
                  ? `${projectName}${matchedBy ? ` · Matched by ${matchedBy}` : ""}`
                  : project
                    ? `Workspace default · inherited by ${project.name}`
                    : "Workspace default"}
              </span>
            </p>
            <small className="chat-guide-note mt-2 block text-muted-foreground">
              {override
                ? [
                    defaultTitle &&
                      `Replaces the workspace guide “${defaultTitle}”.`,
                    guide
                      ? "This guide stays fixed from your first message."
                      : "No workflow guide will be sent with your first message.",
                  ]
                    .filter(Boolean)
                    .join(" ")
                : "Workflow guide, sent with your first message. It isn't shown in the Chat."}
            </small>
            {failure && (
              <small
                role="alert"
                className="mt-2 block text-xs text-muted-foreground"
              >
                {failure}
              </small>
            )}
          </section>
        </PopoverBody>
        {(guide || settingsAction) && (
          <PopoverFooter
            leading={guide ? settingsAction : undefined}
            trailing={
              guide ? (
                <Button
                  type="button"
                  size="compact"
                  busy={loading}
                  onClick={() => void openGuide(guide.id)}
                >
                  Open guide
                </Button>
              ) : (
                settingsAction
              )
            }
          />
        )}
      </PopoverContent>
    </Popover>
  );
}
