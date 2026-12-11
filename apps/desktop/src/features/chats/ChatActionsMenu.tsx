import { useId, useRef, useState } from "react";
import {
  Archive,
  Bell,
  BellOff,
  Ellipsis,
  Link2,
  Mail,
  MailOpen,
  Pencil,
  Pin,
  PinOff,
  Search,
  Trash2,
} from "lucide-react";
import { DialogShell } from "@/components/ui/dialog-shell";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Field, FieldGroup, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { IconButton } from "@/components/ui/icon-button";
import { useStatusLine } from "@/components/ui/use-status-line";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import { useChatClient, type Retention } from "@/features/chats/client";
import { validateChatTitle } from "./chat-title";
import { chatFailure, type ChatFailureNotice } from "./failure";
import {
  TRANSCRIPT_DETAIL_OPTIONS,
  isTranscriptDetail,
  setTranscriptDetail,
  useTranscriptDetail,
} from "./transcript-detail";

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

/**
 * The shared actions menu for a Chat list row and the Chat header. The rename
 * dialog keeps its draft on failure, and other action failures go to `onResult`.
 * Archive and Move to Trash act at once and say so in the status line with
 * Undo (DESIGN.md section 12).
 */
export function ChatActionsMenu({
  chat,
  label,
  open,
  onOpenChange,
  onCloseAutoFocus,
  onResult,
  onLink,
  onFind,
  rowAction = false,
}: {
  rowAction?: boolean;
  chat: ActionTarget;
  /** Where the menu can link a record: the Chat header, whose Chat may have no chip row. */
  onLink?: () => void;
  onFind?: () => void;
  /** "Actions for {title}" in rows, "Chat actions" in the header. */
  label: string;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  onCloseAutoFocus?: (event: Event) => void;
  onResult: (failure: ChatFailureNotice | null) => void;
}) {
  const client = useChatClient();
  const statusLine = useStatusLine();
  const detail = useTranscriptDetail();
  const act = (
    name: string,
    action: () => Promise<void>,
    done?: () => void,
  ): void =>
    void action().then(
      () => {
        onResult(null);
        done?.();
      },
      (reason: unknown) =>
        onResult(chatFailure(reason, name, () => act(name, action, done))),
    );
  const trashed = chat.retention === "trashed";
  const titleId = useId();
  const titleErrorId = `${titleId}-error`;
  const trigger = useRef<HTMLButtonElement>(null);
  // Focus stays with the picker or dialog when it opens from this menu.
  const movingFocus = useRef(false);
  const findAfterClose = useRef(false);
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
  return (
    <DropdownMenu
      {...(open !== undefined && { open })}
      {...(onOpenChange && { onOpenChange })}
    >
      <DropdownMenuTrigger asChild>
        <IconButton
          ref={trigger}
          label={label}
          data-chat-actions={!rowAction ? "" : undefined}
          size={rowAction ? "icon-row-action" : "icon-sm"}
        >
          <Ellipsis aria-hidden />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        data-chat-actions-panel={!rowAction ? "" : undefined}
        align="end"
        onCloseAutoFocus={(event) => {
          if (findAfterClose.current) {
            findAfterClose.current = false;
            event.preventDefault();
            trigger.current?.focus({ preventScroll: true });
            onFind?.();
          } else if (movingFocus.current) event.preventDefault();
          else onCloseAutoFocus?.(event);
          movingFocus.current = false;
        }}
      >
        {onFind && (
          <>
            <DropdownMenuItem
              aria-keyshortcuts={ariaKeyShortcuts("chat-find")}
              onSelect={() => {
                findAfterClose.current = true;
              }}
            >
              <Search aria-hidden />
              Find in Chat
              <DropdownMenuShortcut>
                {shortcutLabel("chat-find")}
              </DropdownMenuShortcut>
            </DropdownMenuItem>
            <DropdownMenuSeparator />
          </>
        )}
        {!rowAction && (
          <>
            <DropdownMenuGroup>
              <DropdownMenuLabel>Transcript detail</DropdownMenuLabel>
              <DropdownMenuRadioGroup
                value={detail}
                onValueChange={(value) => {
                  if (isTranscriptDetail(value)) setTranscriptDetail(value);
                }}
              >
                {TRANSCRIPT_DETAIL_OPTIONS.map((option) => (
                  <DropdownMenuRadioItem
                    key={option.value}
                    value={option.value}
                  >
                    {option.label}
                  </DropdownMenuRadioItem>
                ))}
              </DropdownMenuRadioGroup>
            </DropdownMenuGroup>
            <DropdownMenuSeparator />
          </>
        )}
        <DropdownMenuGroup>
          <DropdownMenuItem
            onSelect={() =>
              act(
                chat.unseen
                  ? "mark the Chat as read"
                  : "mark the Chat as unread",
                () =>
                  chat.unseen
                    ? client.markRead(chat.id)
                    : client.markUnread(chat.id),
              )
            }
          >
            {chat.unseen ? (
              <MailOpen aria-hidden="true" />
            ) : (
              <Mail aria-hidden="true" />
            )}
            {chat.unseen ? "Mark as read" : "Mark as unread"}
          </DropdownMenuItem>
          <DropdownMenuItem
            onSelect={() =>
              act(chat.muted ? "unmute the Chat" : "mute the Chat", () =>
                client.setMuted(chat.id, !chat.muted),
              )
            }
          >
            {chat.muted ? (
              <Bell aria-hidden="true" />
            ) : (
              <BellOff aria-hidden="true" />
            )}
            {chat.muted ? "Unmute notifications" : "Mute notifications"}
          </DropdownMenuItem>
        </DropdownMenuGroup>
        {!trashed && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuGroup>
              {chat.retention === "active" && (
                <DropdownMenuItem
                  onSelect={() =>
                    act(chat.pinned ? "unpin the Chat" : "pin the Chat", () =>
                      client.setPinned(chat.id, !chat.pinned),
                    )
                  }
                >
                  {chat.pinned ? <PinOff aria-hidden /> : <Pin aria-hidden />}
                  {chat.pinned ? "Unpin Chat" : "Pin Chat"}
                </DropdownMenuItem>
              )}
              <DropdownMenuItem
                onSelect={() => {
                  movingFocus.current = true;
                  setDraftTitle(chat.title);
                  setRenameFailure(null);
                  setRenameOpen(true);
                }}
              >
                <Pencil aria-hidden="true" />
                Rename Chat…
              </DropdownMenuItem>
              {onLink && (
                <DropdownMenuItem
                  onSelect={() => {
                    movingFocus.current = true;
                    onLink();
                  }}
                >
                  <Link2 aria-hidden="true" />
                  Link a record…
                </DropdownMenuItem>
              )}
            </DropdownMenuGroup>
            <DropdownMenuSeparator />
            <DropdownMenuGroup>
              {chat.retention === "active" && (
                <DropdownMenuItem
                  variant="destructive"
                  onSelect={() =>
                    act(
                      "archive the Chat",
                      () => client.archive(chat.id),
                      () =>
                        statusLine.show({
                          message: "Archived the Chat",
                          undo: () => client.unarchive(chat.id),
                        }),
                    )
                  }
                >
                  <Archive aria-hidden="true" />
                  Archive
                </DropdownMenuItem>
              )}
              <DropdownMenuItem
                variant="destructive"
                onSelect={() =>
                  act(
                    "move the Chat to Trash",
                    () => client.trash(chat.id),
                    () =>
                      statusLine.show({
                        message: "Moved the Chat to Trash",
                        undo: () => client.restore(chat.id),
                      }),
                  )
                }
              >
                <Trash2 aria-hidden="true" />
                Move to Trash
              </DropdownMenuItem>
            </DropdownMenuGroup>
          </>
        )}
      </DropdownMenuContent>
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
        returnFocus={trigger}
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
    </DropdownMenu>
  );
}
