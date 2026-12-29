import { useRef, useState } from "react";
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

type PickOption = (id: string, origin?: Element | null) => void;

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
  onPick: PickOption;
}) {
  const key = shortcut(index);
  const answering = selected === option.id;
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
        {answering ? (
          <>
            <span className="sr-only">{option.label}</span>
            <Spinner size={12} aria-hidden />
          </>
        ) : (
          option.label
        )}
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
  onPick: PickOption;
}) {
  const trigger = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  return (
    <DropdownMenu open={open && selected === null} onOpenChange={setOpen}>
      <DropdownMenuTrigger asChild>
        <IconButton
          ref={trigger}
          type="button"
          size="icon-compact"
          variant="default"
          label="More ways to allow"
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
        aria-label="More ways to allow"
        align="end"
        onKeyDown={(event) => {
          if (
            event.altKey ||
            event.ctrlKey ||
            event.metaKey ||
            event.nativeEvent.isComposing ||
            event.repeat ||
            !/^[1-9]$/.test(event.key)
          )
            return;
          const matching = options.find(
            ({ index }) => shortcut(index) === event.key,
          );
          if (!matching) return;
          event.preventDefault();
          setOpen(false);
          onPick(matching.option.id, trigger.current);
        }}
      >
        {options.map(({ option, index }) => {
          const key = shortcut(index);
          return (
            <DropdownMenuItem
              key={option.id}
              aria-keyshortcuts={key}
              disabled={selected !== null}
              onSelect={() => onPick(option.id, trigger.current)}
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
  onPick: PickOption;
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
