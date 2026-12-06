import { useRef, type RefObject } from "react";
import {
  Archive,
  ArrowUpRight,
  Bell,
  BellOff,
  Ellipsis,
  Link2,
  Mail,
  MailOpen,
  Pencil,
  Pin,
  PinOff,
  Trash2,
} from "lucide-react";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { useMenuParts } from "@/components/ui/menu-parts";
import type { ChatFailureNotice } from "./failure";
import {
  useChatActions,
  type ActionTarget,
  type ChatActions,
} from "./use-chat-actions";

/**
 * A Chat's rows, written once for the ⋯ menu and the right-click menu. Groups:
 * Open · Change · Danger. `↵` shows only where Open is offered (the list row).
 */
export function ChatActionRows({
  actions,
  onOpen,
}: {
  actions: ChatActions;
  onOpen?: (() => void) | undefined;
}) {
  const { Item, Separator, Shortcut } = useMenuParts();
  const { chat } = actions;
  const trashed = chat.retention === "trashed";
  return (
    <>
      {onOpen && (
        <>
          <Item onSelect={onOpen}>
            <ArrowUpRight aria-hidden="true" />
            Open
            <Shortcut>↵</Shortcut>
          </Item>
          <Separator />
        </>
      )}
      <Item onSelect={actions.markRead}>
        {chat.unseen ? (
          <MailOpen aria-hidden="true" />
        ) : (
          <Mail aria-hidden="true" />
        )}
        {chat.unseen ? "Mark as read" : "Mark as unread"}
      </Item>
      <Item onSelect={actions.mute}>
        {chat.muted ? (
          <Bell aria-hidden="true" />
        ) : (
          <BellOff aria-hidden="true" />
        )}
        {chat.muted ? "Unmute notifications" : "Mute notifications"}
      </Item>
      {!trashed && (
        <>
          {chat.retention === "active" && (
            <Item onSelect={actions.pin}>
              {chat.pinned ? <PinOff aria-hidden /> : <Pin aria-hidden />}
              {chat.pinned ? "Unpin Chat" : "Pin Chat"}
            </Item>
          )}
          <Item onSelect={actions.rename}>
            <Pencil aria-hidden="true" />
            Rename…
          </Item>
          {actions.link && (
            <Item onSelect={actions.link}>
              <Link2 aria-hidden="true" />
              Link a record…
            </Item>
          )}
          <Separator />
          {chat.retention === "active" && (
            <Item variant="destructive" onSelect={actions.archive}>
              <Archive aria-hidden="true" />
              Archive
            </Item>
          )}
          <Item variant="destructive" onSelect={actions.trash}>
            <Trash2 aria-hidden="true" />
            Move to Trash
          </Item>
        </>
      )}
    </>
  );
}

/** The ⋯ button and its menu over a Chat's actions. */
export function ChatMoreMenu({
  actions,
  label,
  open,
  onOpenChange,
  onCloseAutoFocus,
  trigger,
  rowAction = false,
}: {
  actions: ChatActions;
  label: string;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  onCloseAutoFocus?: (event: Event) => void;
  trigger?: RefObject<HTMLButtonElement | null>;
  rowAction?: boolean;
}) {
  return (
    <DropdownMenu
      {...(open !== undefined && { open })}
      {...(onOpenChange && { onOpenChange })}
    >
      <DropdownMenuTrigger asChild>
        <IconButton
          ref={trigger}
          label={label}
          size={rowAction ? "icon-row-action" : "icon-sm"}
        >
          <Ellipsis aria-hidden />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        align="end"
        onCloseAutoFocus={(event) => {
          actions.closeFocus(event, onCloseAutoFocus);
        }}
      >
        <ChatActionRows actions={actions} />
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/**
 * The shared actions menu for the Chat header: the ⋯ button, Rename and the
 * link picker's door. Archive and Move to Trash act at once with Undo.
 */
export function ChatActionsMenu({
  chat,
  label,
  onResult,
  onLink,
}: {
  chat: ActionTarget;
  /** "Chat actions" in the header. */
  label: string;
  /** Where the menu can link a record: the Chat header, whose Chat may have no chip row. */
  onLink?: () => void;
  onResult: (failure: ChatFailureNotice | null) => void;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  const actions = useChatActions({
    chat,
    onResult,
    onLink,
    returnFocus: trigger,
  });
  return (
    <>
      <ChatMoreMenu actions={actions} label={label} trigger={trigger} />
      {actions.dialog}
    </>
  );
}
