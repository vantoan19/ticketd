import {
  createContext,
  useContext,
  useId,
  useRef,
  type ComponentProps,
  type KeyboardEvent,
  type ReactNode,
  type Ref,
  type RefObject,
} from "react";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Tooltip } from "@/components/ui/tooltip";
import { setTooltipAutoFocusIntent } from "./tooltip-focus-intent";
import {
  compactPopoverRows,
  compactPopoverRowControl,
} from "./use-compact-popover-focus";
import "./compact-popover.css";

const KeyboardActivation = createContext<RefObject<boolean> | null>(null);

export function CompactPopover(props: ComponentProps<typeof Popover>) {
  const keyboard = useRef(false);
  return (
    <KeyboardActivation value={keyboard}>
      <Popover {...props} />
    </KeyboardActivation>
  );
}

export function CompactPopoverTrigger({
  onClick,
  ...props
}: ComponentProps<typeof PopoverTrigger>) {
  const keyboardRef = useContext(KeyboardActivation);
  return (
    <PopoverTrigger
      {...props}
      onClick={(event) => {
        onClick?.(event);
        if (keyboardRef) {
          // Native Enter and Space activation dispatch a click without a pointer count.
          keyboardRef.current =
            !event.defaultPrevented &&
            event.detail === 0 &&
            event.currentTarget.getAttribute("aria-expanded") === "false";
        }
      }}
    />
  );
}

function moveBetweenRows(event: KeyboardEvent<HTMLDivElement>) {
  const direction =
    event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
  if (!direction) return;
  const rows = compactPopoverRows(event.currentTarget);
  const active = document.activeElement;
  const current =
    active
      ?.closest("[data-slot='compact-popover-row']")
      ?.querySelector(compactPopoverRowControl) ?? active;
  const at = rows.indexOf(current as HTMLElement);
  const next = rows[at + direction];
  if (!next || at < 0) return;
  event.preventDefault();
  next.focus();
}

/** A grouped, independently scrolling list beside a compact trigger. */
export function CompactPopoverContent({
  wide = false,
  onOpenAutoFocus,
  ...props
}: Omit<ComponentProps<typeof PopoverContent>, "variant" | "onKeyDown"> & {
  wide?: boolean;
}) {
  const keyboardRef = useContext(KeyboardActivation);
  return (
    <PopoverContent
      side="top"
      align="start"
      sideOffset={8}
      variant="compact-activity"
      data-compact-rows={wide ? "wide" : ""}
      onKeyDown={moveBetweenRows}
      onOpenAutoFocus={(event) => {
        const keyboardOpen = keyboardRef?.current;
        if (keyboardRef) keyboardRef.current = false;
        onOpenAutoFocus?.(event);
        if (!event.defaultPrevented && event.target instanceof HTMLElement) {
          setTooltipAutoFocusIntent(event.target, keyboardOpen ?? false);
        }
      }}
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
  titleStyle,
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
  titleStyle?: "code" | undefined;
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
          <span data-title-style={titleStyle}>{title}</span>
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
