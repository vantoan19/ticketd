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
import { Spinner } from "@/components/ui/spinner";
import { Tooltip } from "@/components/ui/tooltip";
import { ChevronDown } from "@/lib/icons";
import type { PendingRequest } from "@/features/chats/model";

export type IndexedOption = {
  option: PendingRequest["options"][number];
  index: number;
};

function shortcut(index: number) {
  return index < 9 ? String(index + 1) : undefined;
}

function ApprovalButton({
  item: { option, index },
  primary = false,
  selected,
  onPick,
}: {
  item: IndexedOption;
  primary?: boolean;
  selected: string | null;
  onPick: (id: string) => void;
}) {
  const key = shortcut(index);
  return (
    <Tooltip content={option.label} {...(key && { shortcut: key })}>
      <Button
        type="button"
        variant={primary ? "default" : "secondary"}
        size="compact-wrap"
        data-choice={index}
        data-approval-primary={primary ? "" : undefined}
        busy={selected !== null}
        aria-keyshortcuts={key}
        onClick={() => onPick(option.id)}
      >
        {option.label}
        {selected === option.id && <Spinner size={12} aria-hidden />}
      </Button>
    </Tooltip>
  );
}

function MoreGrants({
  options,
  selected,
  onPick,
}: {
  options: readonly IndexedOption[];
  selected: string | null;
  onPick: (id: string) => void;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  const decision = useRef<string | null>(null);
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <IconButton
          ref={trigger}
          type="button"
          size="icon-compact"
          variant="default"
          label="More approval options"
          data-approval-menu-trigger=""
          busy={selected !== null}
        >
          {options.some(({ option }) => option.id === selected) ? (
            <Spinner size={12} aria-hidden />
          ) : (
            <ChevronDown aria-hidden />
          )}
        </IconButton>
      </DropdownMenuTrigger>
      <DropdownMenuContent
        aria-label="More approval options"
        align="end"
        onCloseAutoFocus={(event) => {
          const id = decision.current;
          if (!id) return;
          decision.current = null;
          // Answer from the opener so the request's focus-return logic also
          // works when a choice came from a portaled menu.
          event.preventDefault();
          trigger.current?.focus({ preventScroll: true });
          onPick(id);
        }}
      >
        {options.map(({ option, index }) => {
          const key = shortcut(index);
          return (
            <DropdownMenuItem
              key={option.id}
              aria-keyshortcuts={key}
              disabled={selected !== null}
              onSelect={() => {
                decision.current = option.id;
              }}
            >
              <span className="min-w-0 wrap-anywhere">{option.label}</span>
              {key && (
                <DropdownMenuShortcut aria-hidden>{key}</DropdownMenuShortcut>
              )}
            </DropdownMenuItem>
          );
        })}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

export function ApprovalActions({
  deny,
  grants,
  selected,
  onPick,
}: {
  deny: IndexedOption | undefined;
  grants: readonly IndexedOption[];
  selected: string | null;
  onPick: (id: string) => void;
}) {
  const [primary, ...more] = grants;
  const denyButton = deny ? (
    <span className="chat-approval-deny">
      <ApprovalButton item={deny} selected={selected} onPick={onPick} />
    </span>
  ) : null;
  const denyFirst = deny && (!primary || deny.index < primary.index);
  return (
    <div className="chat-request-footer" data-slot="approval-footer">
      {denyFirst && denyButton}
      {primary && (
        <div
          className="chat-approval-grants"
          data-split={more.length ? "" : undefined}
        >
          <ApprovalButton
            item={primary}
            primary
            selected={selected}
            onPick={onPick}
          />
          {more.length > 0 && (
            <MoreGrants options={more} selected={selected} onPick={onPick} />
          )}
        </div>
      )}
      {!denyFirst && denyButton}
    </div>
  );
}
