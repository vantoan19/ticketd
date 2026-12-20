import { useId, useRef, useState, type ReactNode, type RefObject } from "react";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { useStatusLine } from "@/components/ui/use-status-line";
import { useChatClient, type Retention } from "@/features/chats/client";
import { useOwnerEndingGuard } from "@/features/tabs/owner-ending";
import { validateChatTitle } from "./chat-title";
import { chatFailure, type ChatFailureNotice } from "./failure";

/** What the menu needs to know about the Chat it acts on. */
export type ActionTarget = {
  id: string;
  title: string;
  retention: Retention;
  muted: boolean;
  pinned?: boolean | undefined;
  /** Shows Mark as read instead of Mark as unread. */
  unseen: boolean;
};

/** The handlers a Chat's rows call; one set serves the ⋯ menu and the right-click menu. */
export type ChatActions = {
  chat: ActionTarget;
  /** Every action but Rename and Link a record answers here and in the status line. */
  markRead: () => void;
  mute: () => void;
  pin: () => void;
  rename: () => void;
  link: (() => void) | undefined;
  archive: () => void;
  trash: () => void;
  /**
   * Closing the ⋯ menu: focus stays where a dialog or picker the menu opened
   * has it, else `otherwise` decides.
   */
  closeFocus: (event: Event, otherwise?: (event: Event) => void) => void;
  /** The rename dialog; render it beside the menu's owner. */
  dialog: ReactNode;
};

/**
 * The state behind a Chat's actions: the mutations, the status-line Undo for
 * Archive and Move to Trash (DESIGN.md section 12), and the rename dialog,
 * which keeps its draft on failure. It lives with the row, not the menu, so a
 * dialog opened from a right-click menu outlives that menu's close.
 */
export function useChatActions({
  chat,
  onResult,
  onLink,
  returnFocus,
}: {
  chat: ActionTarget;
  onResult: (failure: ChatFailureNotice | null) => void;
  onLink?: (() => void) | undefined;
  /** Where focus goes when the rename dialog closes. */
  returnFocus: RefObject<HTMLElement | null>;
}): ChatActions {
  const client = useChatClient();
  const statusLine = useStatusLine();
  const ownerEnding = useOwnerEndingGuard();
  const act = (
    name: string,
    action: () => Promise<void>,
    done?: () => void,
  ): Promise<void> =>
    action().then(
      () => {
        onResult(null);
        done?.();
      },
      (reason: unknown) =>
        onResult(chatFailure(reason, name, () => void act(name, action, done))),
    );
  const titleId = useId();
  const titleErrorId = `${titleId}-error`;
  const movingFocus = useRef(false);
  const [renameOpen, setRenameOpen] = useState(false);
  const [draftTitle, setDraftTitle] = useState("");
  const [saving, setSaving] = useState(false);
  const [renameFailure, setRenameFailure] = useState<ChatFailureNotice | null>(
    null,
  );
  const title = validateChatTitle(draftTitle);
  const blockedReason = title.error;

  async function saveTitle() {
    if (saving || title.error !== null) return;
    setSaving(true);
    setRenameFailure(null);
    try {
      await client.rename(chat.id, title.title);
      onResult(null);
      setRenameOpen(false);
    } catch (reason) {
      setRenameFailure(chatFailure(reason, "rename the Chat"));
    } finally {
      setSaving(false);
    }
  }
  return {
    chat,
    closeFocus: (event, otherwise) => {
      if (movingFocus.current) event.preventDefault();
      else otherwise?.(event);
      movingFocus.current = false;
    },
    markRead: () =>
      void act(
        chat.unseen ? "mark the Chat as read" : "mark the Chat as unread",
        () =>
          chat.unseen ? client.markRead(chat.id) : client.markUnread(chat.id),
      ),
    mute: () =>
      void act(chat.muted ? "unmute the Chat" : "mute the Chat", () =>
        client.setMuted(chat.id, !chat.muted),
      ),
    pin: () =>
      void act(chat.pinned ? "unpin the Chat" : "pin the Chat", () =>
        client.setPinned(chat.id, !chat.pinned),
      ),
    rename: () => {
      movingFocus.current = true;
      setDraftTitle(chat.title);
      setRenameFailure(null);
      setRenameOpen(true);
    },
    link:
      onLink &&
      (() => {
        movingFocus.current = true;
        onLink();
      }),
    archive: () =>
      void ownerEnding.guard(
        {
          owner: { kind: "chat", id: chat.id },
          name: chat.title,
          action: "archive",
          returnFocus,
        },
        () =>
          act(
            "archive the Chat",
            () => client.archive(chat.id),
            () =>
              statusLine.show({
                message: "Archived the Chat",
                undo: () => client.unarchive(chat.id),
              }),
          ),
      ),
    trash: () =>
      void ownerEnding.guard(
        {
          owner: { kind: "chat", id: chat.id },
          name: chat.title,
          action: "trash",
          returnFocus,
        },
        () =>
          act(
            "move the Chat to Trash",
            () => client.trash(chat.id),
            () =>
              statusLine.show({
                message: "Moved the Chat to Trash",
                undo: () => client.restore(chat.id),
              }),
          ),
      ),
    dialog: (
      <>
        <DialogShell
          open={renameOpen}
          onOpenChange={setRenameOpen}
          title="Rename Chat"
          size="sm"
          primaryLabel="Save name"
          blockedReason={saving ? "Saving…" : blockedReason}
          blockedReasonId={titleErrorId}
          busy={saving}
          onSubmit={() => void saveTitle()}
          returnFocus={returnFocus}
          error={
            renameFailure && <FailureAlert failure={renameFailure.failure} />
          }
        >
          <FieldGroup>
            <Field data-invalid={blockedReason ? true : undefined}>
              <FieldLabel htmlFor={titleId}>Chat title</FieldLabel>
              <Input
                id={titleId}
                aria-invalid={blockedReason ? true : undefined}
                aria-describedby={blockedReason ? titleErrorId : undefined}
                value={draftTitle}
                readOnly={saving}
                onFocus={(event) => event.currentTarget.select()}
                onChange={(event) => {
                  setDraftTitle(event.target.value);
                  setRenameFailure(null);
                }}
              />
            </Field>
          </FieldGroup>
        </DialogShell>
        {ownerEnding.dialog}
      </>
    ),
  };
}
