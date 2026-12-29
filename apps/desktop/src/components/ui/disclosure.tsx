import {
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
  type Ref,
  type RefObject,
} from "react";
import { Button } from "@/components/ui/button";
import { Count } from "@/components/ui/count";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Expand } from "@/components/ui/motion";
import { renderedLines } from "@/components/ui/rendered-lines";
import { useClampedFocus, type RevealClampedFocus } from "./use-clamped-focus";
import "./disclosure.css";
import "./patterns.css";

/**
 * A labelled section that opens in place: a 16px chevron that turns down,
 * the label at 14/20 and an optional count. One level only; it replaces every
 * raw `<details>`. Closed content stays mounted but inert. It opens on the
 * smooth spring while its rows fade up one after another (the first seven), and
 * closes with the height while the content fades. Controlled with `open` and
 * `onOpenChange`, or left to itself with `defaultOpen`.
 */
export function Disclosure({
  label,
  "aria-label": ariaLabel,
  count,
  variant,
  defaultOpen = false,
  closeOnEscape = false,
  triggerRef,
  ref,
  open: controlled,
  onOpenChange,
  className,
  iconSize,
  children,
}: {
  label: ReactNode;
  "aria-label"?: string;
  count?: number | string;
  /** 12 in a dense inspector. */
  iconSize?: 12 | 14;
  variant?: "gutter" | "caption" | "compact-list";
  defaultOpen?: boolean;
  closeOnEscape?: boolean;
  triggerRef?: RefObject<HTMLButtonElement | null>;
  ref?: Ref<HTMLDivElement>;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  className?: string;
  children: ReactNode;
}) {
  const [own, setOwn] = useState(defaultOpen);
  const open = controlled ?? own;
  const body = useId();
  const localTrigger = useRef<HTMLButtonElement>(null);
  const trigger = triggerRef ?? localTrigger;
  function changeOpen(next: boolean) {
    setOwn(next);
    onOpenChange?.(next);
  }
  return (
    <div
      ref={ref}
      data-slot="disclosure"
      data-variant={variant}
      className={className}
      onKeyDown={
        closeOnEscape
          ? (event) => {
              if (
                !open ||
                event.defaultPrevented ||
                event.nativeEvent.isComposing ||
                event.key !== "Escape"
              )
                return;
              event.preventDefault();
              event.stopPropagation();
              trigger.current?.focus();
              changeOpen(false);
            }
          : undefined
      }
    >
      <button
        ref={trigger}
        type="button"
        className="ui-disclosure-trigger"
        aria-label={ariaLabel}
        aria-expanded={open}
        aria-controls={body}
        onClick={() => changeOpen(!open)}
      >
        <DesktopIcon
          name="ChevronRight"
          {...(iconSize && { size: iconSize })}
        />
        <span>{label}</span>
        {count !== undefined && " "}
        {count !== undefined && <Count>{count}</Count>}
      </button>
      {/* Kept mounted while closed, as <details> is, so state inside survives;
          Expand keeps it inert and out of the accessibility tree. */}
      <Expand open={open}>
        <div id={body} className="ui-disclosure-body" aria-hidden={!open}>
          {children}
        </div>
      </Expand>
    </div>
  );
}

/**
 * Long text kept to about `lines` lines with a fade, then "Show more" and
 * "Show less" at the text edge. Whether to clamp is decided by the rendered
 * line count, never by characters, so a one-line message never offers more.
 */
export function Clamp({
  lines = 8,
  className,
  children,
  variant,
  expandLabel = "Show more",
  revealFocused,
}: {
  lines?: number;
  className?: string;
  children: ReactNode;
  variant?: "quiet-disclosure";
  expandLabel?: string;
  revealFocused?: RevealClampedFocus;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [overflows, setOverflows] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const onBodyFocus = useClampedFocus(
    box,
    overflows && !expanded,
    () => setExpanded(true),
    revealFocused,
  );
  useLayoutEffect(() => {
    const element = box.current;
    if (!element || expanded) return;
    const measure = () => setOverflows(renderedLines(element) > lines);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [expanded, children, lines]);
  const id = useId();
  const quiet = variant === "quiet-disclosure";
  return (
    <div data-slot="clamp" data-variant={variant} className={className}>
      <div
        ref={box}
        id={id}
        className="ui-clamp-body"
        data-clamped={expanded ? undefined : ""}
        data-overflows={overflows && !expanded ? "" : undefined}
        style={{ "--clamp-lines": lines } as React.CSSProperties}
        onFocus={onBodyFocus}
      >
        {children}
      </div>
      {(overflows || expanded) && (
        <div className="ui-clamp-toggle">
          <Button
            variant={quiet ? "ghost" : "link"}
            size={quiet ? "quiet-disclosure" : "inline"}
            aria-expanded={expanded}
            aria-controls={id}
            onClick={() => setExpanded(!expanded)}
          >
            {quiet && (
              <DesktopIcon
                name={expanded ? "ChevronUp" : "ChevronDown"}
                size={12}
              />
            )}
            {expanded ? "Show less" : expandLabel}
          </Button>
        </div>
      )}
    </div>
  );
}
