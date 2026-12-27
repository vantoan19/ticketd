import { ArrowUp, ChevronDown, CornerUpRight, ListPlus } from "@/lib/icons";
import { useRef } from "react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuShortcut,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import { ariaKeyShortcuts, shortcutLabel } from "@/lib/shortcuts";
import type { ComposerControls } from "@/features/chats/model";

const WORD = {
  start: "Start Chat",
  send: "Send",
  queue: "Queue",
} as const;
const ICON = {
  start: ArrowUp,
  send: ArrowUp,
  queue: ListPlus,
} as const;

/**
 * The composer's one send button: an icon and the word the turn sets. It submits
 * the form, so Enter and a click do the same. While a turn runs it says Queue;
 * where the harness can steer, a caret opens the pointer path to Steer now (and
 * Queue).
 */
export function SendButton({
  controls,
  busy,
  onSteer,
  onQueue,
  iconOnly = false,
}: {
  /** An Agent's Home draws the arrow alone. */
  iconOnly?: boolean;
  controls: ComposerControls;
  busy: boolean;
  onSteer: () => void;
  onQueue: () => void;
}) {
  const { send, label, enabled, queues, steers, effect } = controls;
  const word = label ?? WORD[send];
  const steerItem = useRef<HTMLDivElement>(null);
  const Icon = ICON[send];
  const chord = shortcutLabel("chat-steer");
  const description = [steers && `${chord} steers it instead.`, effect]
    .filter(Boolean)
    .join(" ");
  const button = (
    <Button
      type="submit"
      data-send-mode={send}
      size={iconOnly ? "icon-control" : "compact"}
      // Queue stays lighter while a turn runs (LIVE-15).
      variant={send === "queue" ? "secondary" : "default"}
      disabled={busy || !enabled}
      aria-keyshortcuts="Enter"
      {...(description && { "aria-description": description })}
    >
      <Icon aria-hidden />{" "}
      {iconOnly ? <span className="sr-only">{word}</span> : word}
    </Button>
  );
  return (
    <div className="chat-send">
      <Tooltip
        content={(!steers && effect) || word}
        shortcut={shortcutLabel("chat-send")}
      >
        <span className="chat-send-tip">{button}</span>
      </Tooltip>
      {steers && (
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <IconButton
              type="button"
              label="More ways to send"
              size="icon-compact"
              variant="secondary"
              disabled={busy || (!enabled && !queues)}
            >
              <ChevronDown aria-hidden />
            </IconButton>
          </DropdownMenuTrigger>
          <DropdownMenuContent
            align="end"
            onKeyDownCapture={(event) => {
              if (
                event.key !== "Enter" ||
                event.shiftKey ||
                event.nativeEvent.isComposing ||
                !(event.metaKey || event.ctrlKey)
              )
                return;
              // Radix otherwise treats modified Enter as selecting the focused item.
              event.preventDefault();
              steerItem.current?.click();
            }}
          >
            <DropdownMenuItem
              ref={steerItem}
              disabled={busy || !enabled}
              onSelect={onSteer}
              aria-keyshortcuts={ariaKeyShortcuts("chat-steer")}
            >
              <CornerUpRight aria-hidden />
              <span className="chat-send-item">
                Steer now
                {effect && <small>{effect}</small>}
              </span>
              <DropdownMenuShortcut>{chord}</DropdownMenuShortcut>
            </DropdownMenuItem>
            <DropdownMenuItem
              disabled={busy || !queues}
              onSelect={onQueue}
              aria-keyshortcuts={ariaKeyShortcuts("chat-send")}
            >
              <ListPlus aria-hidden />
              <span className="chat-send-item">Queue</span>
              <DropdownMenuShortcut>
                {shortcutLabel("chat-send")}
              </DropdownMenuShortcut>
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      )}
    </div>
  );
}
