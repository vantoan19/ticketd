import { useMemo, useRef, useState, type KeyboardEvent } from "react";
import { ArrowUpRight, Check, Globe } from "@/features/tabs/icons";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
} from "@/components/ui/popover";

export interface WebLinkChoiceMenuProps {
  open: boolean;
  url: string;
  host: string;
  anchor: HTMLElement | null;
  onOpenChange: (open: boolean) => void;
  onChoose: (destination: "in-app" | "external", remember: boolean) => void;
}

const ROW_CLASS =
  "relative flex min-h-8 w-full cursor-default items-center gap-2 rounded-md px-2 py-1.5 text-left text-sm text-foreground outline-hidden select-none hover:bg-accent focus:bg-accent focus-visible:bg-accent";

function WebLinkChoiceMenuContent({
  host,
  firstItemRef,
  onOpenChange,
  onChoose,
}: {
  host: string;
  firstItemRef: React.RefObject<HTMLButtonElement | null>;
  onOpenChange: (open: boolean) => void;
  onChoose: (destination: "in-app" | "external", remember: boolean) => void;
}) {
  const [always, setAlways] = useState(false);
  const secondItemRef = useRef<HTMLButtonElement>(null);
  const alwaysItemRef = useRef<HTMLButtonElement>(null);

  const handleKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Tab") {
      event.preventDefault();
      onOpenChange(false);
      return;
    }
    const items = [
      firstItemRef.current,
      secondItemRef.current,
      alwaysItemRef.current,
    ].filter((el): el is HTMLButtonElement => el !== null);
    if (items.length === 0) return;
    const currentIndex = items.indexOf(
      document.activeElement as HTMLButtonElement,
    );
    if (event.key === "ArrowDown") {
      event.preventDefault();
      items[(currentIndex + 1 + items.length) % items.length]?.focus();
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      items[(currentIndex - 1 + items.length) % items.length]?.focus();
    } else if (event.key === "Home") {
      event.preventDefault();
      items[0]?.focus();
    } else if (event.key === "End") {
      event.preventDefault();
      items[items.length - 1]?.focus();
    }
  };

  return (
    <div
      role="menu"
      aria-label={`Open ${host}`}
      className="flex flex-col p-1.25"
      onKeyDown={handleKeyDown}
    >
      <div className="truncate px-2 pt-2 pb-1 text-xs/4 text-muted-foreground">
        {host}
      </div>
      <button
        ref={firstItemRef}
        type="button"
        role="menuitem"
        className={ROW_CLASS}
        onClick={() => onChoose("in-app", always)}
      >
        <Globe
          className="size-3.5 shrink-0 text-muted-foreground"
          aria-hidden
        />
        <span className="truncate">Open in ticketd</span>
      </button>
      <button
        ref={secondItemRef}
        type="button"
        role="menuitem"
        className={ROW_CLASS}
        onClick={() => onChoose("external", always)}
      >
        <ArrowUpRight
          className="size-3.5 shrink-0 text-muted-foreground"
          aria-hidden
        />
        <span className="truncate">Open in your browser</span>
      </button>
      <div
        role="separator"
        className="-mx-1.25 my-1 h-px bg-(--group-hairline)"
      />
      <button
        ref={alwaysItemRef}
        type="button"
        role="menuitemcheckbox"
        aria-checked={always}
        className={`${ROW_CLASS} justify-between`}
        onClick={() => setAlways((current) => !current)}
      >
        <span className="truncate">Always do this</span>
        <Check
          className={
            always
              ? "size-3.5 shrink-0 text-foreground"
              : "invisible size-3.5 shrink-0"
          }
          aria-hidden
        />
      </button>
    </div>
  );
}

/**
 * Anchored 240px link-choice popover shown on plain web link clicks when the
 * Browser › Open links preference is "Ask each time".
 */
export function WebLinkChoiceMenu({
  open,
  url,
  host,
  anchor,
  onOpenChange,
  onChoose,
}: WebLinkChoiceMenuProps) {
  const firstItemRef = useRef<HTMLButtonElement>(null);
  const anchorRef = useMemo(
    () => (anchor ? { current: anchor } : undefined),
    [anchor],
  );
  const visible = open && anchorRef !== undefined;

  return (
    <Popover open={visible} onOpenChange={onOpenChange}>
      {anchorRef && <PopoverAnchor virtualRef={anchorRef} />}
      <PopoverContent
        variant="form-footer"
        align="start"
        side="bottom"
        sideOffset={5}
        className="w-60"
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          firstItemRef.current?.focus();
        }}
      >
        {visible && (
          <WebLinkChoiceMenuContent
            key={url}
            host={host}
            firstItemRef={firstItemRef}
            onOpenChange={onOpenChange}
            onChoose={onChoose}
          />
        )}
      </PopoverContent>
    </Popover>
  );
}
