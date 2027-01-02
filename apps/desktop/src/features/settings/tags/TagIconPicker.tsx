import { useCallback, useRef, useState, type KeyboardEvent } from "react";
import { Ban, Check, ChevronDown, Upload } from "@/features/settings/icons";
import { Button } from "@/components/ui/button";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import {
  PopoverFooter,
  PopoverFooterRow,
} from "@/components/ui/popover-footer";
import { Tooltip } from "@/components/ui/tooltip";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  tagGlyph,
  tagGlyphs,
  type TagGlyph,
} from "@/features/settings/tags/tag-glyphs";
import type { TicketTag } from "@/lib/api/ticket-tag-groups";
import "./tag-icon-picker.css";

// Matches no cell, so a tag without a built-in glyph opens with nothing highlighted.
const NOTHING = "-";

const categories = tagGlyphs.reduce<Record<string, TagGlyph[]>>(
  (groups, glyph) => ({
    ...groups,
    [glyph.category]: [...(groups[glyph.category] ?? []), glyph],
  }),
  {},
);

/** "satellite_dish" from a newer ticketd reads as "Satellite dish". */
function wordsFor(name: string) {
  const words = name.replaceAll("_", " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/**
 * cmdk moves through items in a line. In the grid, left and right step by one
 * and up and down go to the glyph above or below as drawn, across headings.
 */
function moveInGrid(
  event: KeyboardEvent<HTMLDivElement>,
  go: (value: string) => void,
) {
  const key = event.key;
  if (!["ArrowLeft", "ArrowRight", "ArrowUp", "ArrowDown"].includes(key))
    return;
  const cells = [
    ...event.currentTarget.querySelectorAll<HTMLElement>("[cmdk-item]"),
  ];
  if (cells.length === 0) return;
  event.preventDefault();
  const index = cells.findIndex(
    (cell) => cell.getAttribute("aria-selected") === "true",
  );
  let next = cells[0]!;
  if (index >= 0) {
    const from = cells[index]!.getBoundingClientRect();
    if (key === "ArrowLeft") next = cells[Math.max(0, index - 1)]!;
    else if (key === "ArrowRight")
      next = cells[Math.min(cells.length - 1, index + 1)]!;
    else {
      const down = key === "ArrowDown";
      const ahead = cells.filter((cell) => {
        const rect = cell.getBoundingClientRect();
        return down ? rect.top >= from.bottom - 1 : rect.bottom <= from.top + 1;
      });
      if (ahead.length === 0) return;
      const tops = ahead.map((cell) => cell.getBoundingClientRect().top);
      const rowTop = down ? Math.min(...tops) : Math.max(...tops);
      const row = ahead.filter(
        (cell) => Math.abs(cell.getBoundingClientRect().top - rowTop) < 1,
      );
      const centre = from.left + from.width / 2;
      const distance = (cell: HTMLElement) => {
        const rect = cell.getBoundingClientRect();
        return Math.abs(rect.left + rect.width / 2 - centre);
      };
      next = row.reduce((best, cell) =>
        distance(cell) < distance(best) ? cell : best,
      );
    }
  }
  go(next.getAttribute("data-value") ?? NOTHING);
  next.scrollIntoView({ block: "nearest" });
}

/**
 * The Icon row's control: a button showing the current icon and its name that
 * opens search and the grouped grid of built-in glyphs, with No icon and
 * Upload image below them.
 */
export function TagIconPicker({
  tag,
  disabled,
  busy,
  onPick,
  onUpload,
}: {
  tag: Pick<TicketTag, "color" | "icon">;
  disabled: boolean;
  /** Saving: looks disabled but keeps focus, so a pick never drops it. */
  busy: boolean;
  /** A glyph name, or null for No icon. */
  onPick: (glyph: string | null) => void;
  onUpload?: () => void;
}) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const current = tag.icon?.kind === "builtin" ? tag.icon.glyph : null;
  const [active, setActive] = useState(current ?? NOTHING);
  // Upload image… opens the file chooser only after focus is back on the Icon button.
  const uploadAfterClose = useRef(false);
  // The current glyph can be far down the grid: open with it in view. A stable
  // ref runs once as the picker mounts, so moving the highlight never scrolls back.
  const showChecked = useCallback((root: HTMLDivElement | null) => {
    if (root)
      requestAnimationFrame(() =>
        root
          .querySelector('[cmdk-item][aria-checked="true"]')
          ?.scrollIntoView({ block: "center" }),
      );
  }, []);
  const label =
    tag.icon?.kind === "image"
      ? "Uploaded image"
      : current
        ? (tagGlyph(current)?.label ?? wordsFor(current))
        : "No icon";
  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (next) {
          setQuery("");
          setActive(current ?? NOTHING);
        }
      }}
    >
      <PopoverTrigger asChild>
        <Button
          type="button"
          variant="outline"
          size="sm"
          disabled={disabled}
          busy={busy}
          aria-label={`Icon: ${label}`}
        >
          {tag.icon ? (
            <TagChoiceIcon color={tag.color} icon={tag.icon} />
          ) : (
            <Ban aria-hidden className="text-muted-foreground" />
          )}
          {label}
          <ChevronDown aria-hidden className="text-muted-foreground" />
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="end"
        variant="form-footer"
        className="w-80"
        aria-label="Icon"
        onCloseAutoFocus={() => {
          if (!uploadAfterClose.current || !onUpload) return;
          uploadAfterClose.current = false;
          // Radix focuses the trigger right after this handler returns.
          setTimeout(onUpload, 0);
        }}
      >
        <div className="tag-icon-body p-1 pb-0">
          <Command
            label="Icons"
            ref={showChecked}
            value={active}
            onValueChange={setActive}
            onKeyDown={(event) => moveInGrid(event, setActive)}
            filter={(value, search, keywords) =>
              [value, ...(keywords ?? [])].some((word) =>
                word.toLowerCase().includes(search.trim().toLowerCase()),
              )
                ? 1
                : 0
            }
          >
            <CommandInput
              autoFocus
              aria-label="Search icons"
              placeholder="Search icons"
              value={query}
              onValueChange={setQuery}
            />
            <CommandList>
              <CommandEmpty>No icons match “{query.trim()}”</CommandEmpty>
              {Object.entries(categories).map(([category, glyphs]) => (
                <CommandGroup key={category} heading={category}>
                  {glyphs.map((glyph) => (
                    <CommandItem
                      key={glyph.name}
                      value={glyph.name}
                      keywords={[glyph.label, ...glyph.keywords]}
                      size="icon"
                      aria-label={glyph.label}
                      aria-checked={glyph.name === current}
                      onSelect={() => {
                        setOpen(false);
                        if (glyph.name !== current) onPick(glyph.name);
                      }}
                    >
                      {/* cmdk's option owns onPointerMove, so the name hangs on a span filling the cell. */}
                      <Tooltip content={glyph.label}>
                        <span className="tag-icon-glyph text-secondary-foreground">
                          <DesktopIcon name={glyph.icon} />
                        </span>
                      </Tooltip>
                    </CommandItem>
                  ))}
                </CommandGroup>
              ))}
            </CommandList>
          </Command>
        </div>
        <PopoverFooter>
          <PopoverFooterRow
            action
            onClick={() => {
              setOpen(false);
              if (tag.icon !== null) onPick(null);
            }}
          >
            <Ban aria-hidden className="text-muted-foreground" />
            No icon
            {tag.icon === null && <Check aria-hidden className="ml-auto" />}
          </PopoverFooterRow>
          {onUpload && (
            <PopoverFooterRow
              action
              onClick={() => {
                uploadAfterClose.current = true;
                setOpen(false);
              }}
            >
              <Upload aria-hidden className="text-muted-foreground" />
              {tag.icon?.kind === "image" ? "Replace image…" : "Upload image…"}
            </PopoverFooterRow>
          )}
        </PopoverFooter>
      </PopoverContent>
    </Popover>
  );
}
