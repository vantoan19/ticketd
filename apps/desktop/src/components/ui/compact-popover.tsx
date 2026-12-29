import {
  useId,
  type ComponentProps,
  type KeyboardEvent,
  type ReactNode,
  type Ref,
} from "react";
import { cn } from "cn";
import { PopoverContent } from "@/components/ui/popover";
import { Tooltip } from "@/components/ui/tooltip";
import "./compact-popover.css";

const ROW_CONTROL =
  "[data-slot='compact-popover-primary'], [data-slot='disclosure'][data-variant='compact-list'] > button";

function moveBetweenRows(event: KeyboardEvent<HTMLDivElement>) {
  const direction =
    event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
  if (!direction) return;
  const rows = [
    ...event.currentTarget.querySelectorAll<HTMLElement>(ROW_CONTROL),
  ].filter((row) => !row.closest("[inert]"));
  const active = document.activeElement;
  const current =
    active
      ?.closest("[data-slot='compact-popover-row']")
      ?.querySelector(ROW_CONTROL) ?? active;
  const at = rows.indexOf(current as HTMLElement);
  const next = rows[at + direction];
  if (!next || at < 0) return;
  event.preventDefault();
  next.focus();
}

/** A grouped, independently scrolling list beside a compact trigger. */
export function CompactPopoverContent({
  wide = false,
  className,
  ...props
}: Omit<ComponentProps<typeof PopoverContent>, "variant" | "onKeyDown"> & {
  wide?: boolean;
}) {
  return (
    <PopoverContent
      side="top"
      align="start"
      sideOffset={8}
      variant="compact-list"
      data-compact-rows={wide ? "wide" : ""}
      className={cn("q-scroll", className)}
      onKeyDown={moveBetweenRows}
      {...props}
    />
  );
}

export function CompactPopoverGroup({
  label,
  children,
}: {
  label?: string | undefined;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <div
      data-slot="compact-popover-group"
      role={label ? "group" : undefined}
      aria-labelledby={label ? id : undefined}
    >
      {label && (
        <p id={id} data-slot="compact-popover-label">
          {label}
        </p>
      )}
      <ul data-slot="compact-popover-list">{children}</ul>
    </div>
  );
}

function rowFocus(anchor: HTMLElement) {
  return anchor.closest<HTMLElement>("[data-slot='compact-popover-primary']");
}

/** The primary button and an optional trailing control are siblings with independent actions. */
export function CompactPopoverRow({
  ref,
  icon,
  title,
  titleClassName,
  detail,
  detailTone,
  meta,
  trailing,
  label,
  onOpen,
}: {
  ref?: Ref<HTMLLIElement>;
  icon: ReactNode;
  title: string;
  titleClassName?: string | undefined;
  detail?: string | undefined;
  detailTone?: "error" | undefined;
  meta?: string;
  trailing?: ReactNode;
  label?: string | undefined;
  onOpen?: (opener: HTMLButtonElement) => void;
}) {
  const content = (
    <>
      <span data-slot="compact-popover-icon">{icon}</span>
      <Tooltip
        content={[title, detail].filter(Boolean).join(" · ")}
        overflowOnly
        focusTarget={rowFocus}
        allowPopoverFocus
      >
        <span data-slot="compact-popover-text">
          <span className={titleClassName}>{title}</span>
          {detail && (
            <span data-slot="compact-popover-detail" data-tone={detailTone}>
              {detail}
            </span>
          )}
        </span>
      </Tooltip>
      {meta && <span data-slot="compact-popover-meta">{meta}</span>}
    </>
  );
  return (
    <li data-slot="compact-popover-row" ref={ref}>
      {onOpen ? (
        <button
          type="button"
          data-slot="compact-popover-primary"
          aria-label={label}
          onClick={(event) => onOpen(event.currentTarget)}
        >
          {content}
        </button>
      ) : (
        <div data-slot="compact-popover-primary" tabIndex={0}>
          {content}
        </div>
      )}
      {trailing}
    </li>
  );
}
