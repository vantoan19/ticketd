import { ChevronDown, ChevronUp, X } from "lucide-react";
import type { Ref } from "react";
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
    <div
      className="flex items-center justify-end gap-1 border-b px-3 py-1"
      role="search"
      aria-label="Find in Chat"
    >
      <Input
        ref={inputRef}
        className="h-8 w-40 min-w-0"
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
      <span
        className="shrink-0 px-1 text-xs text-muted-foreground tabular-nums"
        role="status"
      >
        {query.trim() &&
          (count > 0 ? `${index + 1} of ${count}` : "No matches")}
      </span>
      <IconButton
        label="Previous Chat match"
        size="icon-compact"
        disabled={count === 0}
        onClick={() => onMove(-1)}
      >
        <ChevronUp aria-hidden />
      </IconButton>
      <IconButton
        label="Next Chat match"
        size="icon-compact"
        disabled={count === 0}
        onClick={() => onMove(1)}
      >
        <ChevronDown aria-hidden />
      </IconButton>
      <IconButton
        label="Close Chat search"
        size="icon-compact"
        onClick={onClose}
      >
        <X aria-hidden />
      </IconButton>
    </div>
  );
}
