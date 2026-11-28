import { useContext, useRef, useState, type RefObject } from "react";
import { BookOpenText } from "lucide-react";
import { Button } from "@/components/ui/button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { preserveNewerFocus } from "@/components/ui/use-focus-return";
import { ChatGuideEditor } from "@/features/chats/ChatGuideEditor";
import { useOpenChatGuide } from "@/features/chats/use-open-chat-guide";
import type { Document, DocumentSummary } from "@/features/documents/api";
import { useWorkspaceInstructions } from "@/features/instructions/api";
import { SettingsNavigation } from "@/lib/settings-navigation";

/** The guide the Workspace will send with a New Chat's first message. */
export function NewChatGuide({
  input,
}: {
  input: RefObject<HTMLTextAreaElement | null>;
}) {
  const { value } = useWorkspaceInstructions();
  const guide = value?.guides.find(({ id }) => id === value.active_guide_id);
  const [editor, setEditor] = useState<Document | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);

  return (
    <>
      {guide && (
        <GuidePopover
          key={guide.id}
          guide={guide}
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
  guide,
  trigger,
  onEdit,
  resolveReturnFocus,
}: {
  guide: DocumentSummary;
  trigger: RefObject<HTMLButtonElement | null>;
  onEdit: (document: Document) => void;
  resolveReturnFocus: () => HTMLElement | null;
}) {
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
          <span className="truncate">Guide: {guide.heading}</span>
        </Button>
      </PopoverTrigger>
      <PopoverContent
        aria-label="Workflow guide"
        align="start"
        className="w-70 max-w-(--radix-popover-content-available-width)"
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
        <div className="chat-pop">
          <section aria-label="Workflow guide">
            <div className="chat-pop-title">
              <span className="wrap-anywhere">{guide.heading}</span>
            </div>
            <small className="mt-1 block">
              Workflow guide, sent with your first message. It isn't shown in
              the Chat.
            </small>
            <div className="mt-3 flex flex-wrap gap-2">
              <Button
                variant="outline"
                size="sm"
                busy={loading}
                onClick={() => void openGuide(guide.id)}
              >
                Open guide
              </Button>
              {openSettings && (
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() => {
                    cancel();
                    setOpen(false);
                    openSettings("instructions");
                  }}
                >
                  Open Instructions
                </Button>
              )}
            </div>
            {failure && <small role="alert">{failure}</small>}
          </section>
        </div>
      </PopoverContent>
    </Popover>
  );
}
