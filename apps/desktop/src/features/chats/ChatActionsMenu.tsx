import { TodayMenuItem } from "@/features/today/TodayMenuItem";
import { useRef, type ReactNode, type RefObject } from "react";
import {
  Archive,
  ArrowUpRight,
  Bell,
  BellOff,
  Link2,
  Mail,
  MailOpen,
  Maximize2,
  Minimize2,
  Pencil,
  Pin,
  PinOff,
  Search,
  Trash2,
  X,
} from "@/lib/icons";
import { DesktopIcon } from "@/components/ui/desktop-icon";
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
import { IconButton } from "@/components/ui/icon-button";
import { useMenuParts } from "@/components/ui/menu-parts";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import type { ChatFailureNotice } from "./failure";
import {
  TRANSCRIPT_DETAIL_OPTIONS,
  isTranscriptDetail,
  setTranscriptDetail,
  useTranscriptDetail,
} from "./transcript-detail";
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
      {!trashed && <TodayMenuItem kind="chat" id={chat.id} />}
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
  onFind,
  expanded = false,
  single = false,
  onExpand,
  onReturn,
  onClose,
  rowAction = false,
  extra,
  handOff,
}: {
  actions: ChatActions;
  /** "Actions for {title}" in rows, "Chat actions" in the header. */
  label: string;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  onCloseAutoFocus?: (event: Event) => void;
  trigger?: RefObject<HTMLButtonElement | null>;
  onFind?: (() => void) | undefined;
  expanded?: boolean | undefined;
  single?: boolean | undefined;
  onExpand?: (() => void) | undefined;
  onReturn?: (() => void) | undefined;
  onClose?: (() => void) | undefined;
  rowAction?: boolean;
  /** Rows of this Chat's own, over the actions every Chat has. */
  extra?: ReactNode;
  /** Hand off to Agent and Switch Harness. */
  handOff?: ReactNode;
}) {
  const detail = useTranscriptDetail();
  const fallbackTrigger = useRef<HTMLButtonElement>(null);
  const triggerRef = trigger ?? fallbackTrigger;
  const findAfterClose = useRef(false);
  const showExpand = !rowAction && !expanded && !single && Boolean(onExpand);
  const showReturn = !rowAction && expanded && Boolean(onReturn);
  const showClose = !rowAction && Boolean(onClose);
  return (
    <DropdownMenu
      {...(open !== undefined && { open })}
      {...(onOpenChange && { onOpenChange })}
    >
      <DropdownMenuTrigger asChild>
        <IconButton
          ref={triggerRef}
          label={label}
          data-chat-actions={!rowAction ? "" : undefined}
          size={rowAction ? "icon-row-action" : "icon-compact"}
        >
          <DesktopIcon name="Ellipsis" />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        aria-label={label}
        data-chat-actions-panel={!rowAction ? "" : undefined}
        align="end"
        indicators={!rowAction}
        onCloseAutoFocus={(event) => {
          if (findAfterClose.current) {
            findAfterClose.current = false;
            event.preventDefault();
            triggerRef.current?.focus({ preventScroll: true });
            onFind?.();
          } else {
            actions.closeFocus(event, onCloseAutoFocus);
          }
        }}
      >
        {(onFind || showExpand || showReturn) && (
          <>
            {onFind && (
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
            )}
            {showExpand && (
              <DropdownMenuItem onSelect={() => onExpand?.()}>
                <Maximize2 aria-hidden />
                Expand Chat
              </DropdownMenuItem>
            )}
            {showReturn && (
              <DropdownMenuItem onSelect={() => onReturn?.()}>
                <Minimize2 aria-hidden />
                Show beside the list
              </DropdownMenuItem>
            )}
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
        {extra}
        {handOff}
        <ChatActionRows actions={actions} />
        {showClose && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={() => onClose?.()}>
              <X aria-hidden />
              Close Chat
            </DropdownMenuItem>
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

/** Fallback `⋯` menu used while a Chat is still loading or viewing a sub-agent. */
export function ChatPaneMenu({
  label = "Chat actions",
  onFind,
  expanded = false,
  single = false,
  onExpand,
  onReturn,
  onClose,
}: {
  label?: string;
  onFind?: (() => void) | undefined;
  expanded?: boolean | undefined;
  single?: boolean | undefined;
  onExpand?: (() => void) | undefined;
  onReturn?: (() => void) | undefined;
  onClose?: (() => void) | undefined;
}) {
  const triggerRef = useRef<HTMLButtonElement>(null);
  const findAfterClose = useRef(false);
  const showExpand = !expanded && !single && Boolean(onExpand);
  const showReturn = expanded && Boolean(onReturn);
  if (!onFind && !showExpand && !showReturn && !onClose) return null;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton
          ref={triggerRef}
          label={label}
          data-chat-actions=""
          size="icon-compact"
        >
          <DesktopIcon name="Ellipsis" />
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        aria-label={label}
        data-chat-actions-panel=""
        align="end"
        onCloseAutoFocus={(event) => {
          if (findAfterClose.current) {
            findAfterClose.current = false;
            event.preventDefault();
            triggerRef.current?.focus({ preventScroll: true });
            onFind?.();
          }
        }}
      >
        {onFind && (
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
        )}
        {showExpand && (
          <DropdownMenuItem onSelect={() => onExpand?.()}>
            <Maximize2 aria-hidden />
            Expand Chat
          </DropdownMenuItem>
        )}
        {showReturn && (
          <DropdownMenuItem onSelect={() => onReturn?.()}>
            <Minimize2 aria-hidden />
            Show beside the list
          </DropdownMenuItem>
        )}
        {onClose && (
          <>
            {(onFind || showExpand || showReturn) && <DropdownMenuSeparator />}
            <DropdownMenuItem onSelect={onClose}>
              <X aria-hidden />
              Close Chat
            </DropdownMenuItem>
          </>
        )}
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
  onFind,
  expanded,
  single,
  onExpand,
  onReturn,
  onClose,
  rowAction,
  extra,
  handOff,
}: {
  chat: ActionTarget;
  /** "Chat actions" in the header. */
  label: string;
  /** Where the menu can link a record: the Chat header, whose Chat may have no chip row. */
  onLink?: (() => void) | undefined;
  onFind?: (() => void) | undefined;
  expanded?: boolean | undefined;
  single?: boolean | undefined;
  onExpand?: (() => void) | undefined;
  onReturn?: (() => void) | undefined;
  onClose?: (() => void) | undefined;
  rowAction?: boolean | undefined;
  extra?: ReactNode;
  handOff?: ReactNode;
  onResult: (failure: ChatFailureNotice | null) => void;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  const actions = useChatActions({
    chat,
    onResult,
    ...(onLink && { onLink }),
    returnFocus: trigger,
  });
  return (
    <>
      <ChatMoreMenu
        actions={actions}
        label={label}
        trigger={trigger}
        {...(onFind && { onFind })}
        {...(expanded !== undefined && { expanded })}
        {...(single !== undefined && { single })}
        {...(onExpand && { onExpand })}
        {...(onReturn && { onReturn })}
        {...(onClose && { onClose })}
        {...(rowAction !== undefined && { rowAction })}
        extra={extra}
        handOff={handOff}
      />
      {actions.dialog}
    </>
  );
}
