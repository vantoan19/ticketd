import type { Ref } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";

export function ChatSearchBar({
  query,
  count,
  index,
  inputRef,
  onQuery,
  onMove,
  onClose,
}: {
  query: string;
  count: number;
  index: number;
  inputRef: Ref<HTMLInputElement>;
  onQuery: (query: string) => void;
  onMove: (by: -1 | 1) => void;
  onClose: () => void;
}) {
  return (
    <div className="chat-find" role="search" aria-label="Find in Chat">
      <span className="chat-find-icon">
        <DesktopIcon name="Search" size={14} />
      </span>
      <Input
        ref={inputRef}
        className="chat-find-input"
        type="search"
        aria-label="Find in Chat"
        placeholder="Find in Chat…"
        autoComplete="off"
        spellCheck={false}
        value={query}
        onChange={(event) => onQuery(event.currentTarget.value)}
        onKeyDown={(event) => {
          if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
          event.preventDefault();
          onMove(event.shiftKey ? -1 : 1);
        }}
      />
      <span className="chat-find-count" role="status">
        {query.trim() &&
          (count > 0 ? `${index + 1} of ${count}` : "No matches")}
      </span>
      <IconButton
        label="Previous Chat match"
        size="icon-compact"
        disabled={count === 0}
        onClick={() => onMove(-1)}
      >
        <DesktopIcon name="ChevronUp" />
      </IconButton>
      <IconButton
        label="Next Chat match"
        size="icon-compact"
        disabled={count === 0}
        onClick={() => onMove(1)}
      >
        <DesktopIcon name="ChevronDown" />
      </IconButton>
      <IconButton
        label="Close Chat search"
        size="icon-compact"
        onClick={onClose}
      >
        <DesktopIcon name="X" />
      </IconButton>
    </div>
  );
}
