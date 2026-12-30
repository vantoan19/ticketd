import {
  use,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { m, useIsPresent } from "motion/react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { Appear, Presence } from "@/components/ui/motion";
import { StatusDot } from "@/components/ui/status-dot";
import { FailureDetails } from "@/components/ui/failure-alert";
import { describeFailure } from "@/lib/api/describe-failure";
import { enterTransition, exitTransition } from "@/lib/motion-tokens";
import {
  STATUS_LINE_TIMINGS,
  StatusLineClearanceContext,
  StatusLineContext,
  type StatusLineAction,
  type StatusLineMessage,
} from "@/components/ui/use-status-line";
import "./patterns.css";

type Shown = StatusLineMessage & { id: number; failedAction?: string };
type Lines = { foreground: Shown | null; background: Shown[] };

function visibleLine(lines: Lines) {
  return lines.foreground ?? lines.background[0] ?? null;
}

/** Shares the prompt's position with the panes in this window. */
export function StatusLineBoundary({ children }: { children: ReactNode }) {
  const [prompt, setPrompt] = useState<HTMLElement | null>(null);
  const clearance = useMemo(() => ({ prompt, setPrompt }), [prompt]);
  return (
    <StatusLineClearanceContext value={clearance}>
      {children}
    </StatusLineClearanceContext>
  );
}

/**
 * The pane's status line: the one transient surface (DESIGN.md section 12).
 * Wrap a pane's content in a region; the line floats 8px above the bottom
 * edge of the region's parent element, centred, 40px tall, at most 480px
 * wide. The newest foreground message replaces the last. Distinct background
 * warnings wait until the foreground clears. Outcomes last 4s, 10s with
 * Undo, failures until dismissed. Hover or focus pauses the clock.
 */
export function StatusLineRegion({
  children,
  host,
  inside = false,
}: {
  children: ReactNode;
  /** The pane element, when it is not the region's parent (the region wraps it). */
  host?: React.RefObject<HTMLElement | null>;
  /** Keep actions within a modal pane's focus trap. Its parent positions the line. */
  inside?: boolean;
}) {
  const [lines, setLines] = useState<Lines>({
    foreground: null,
    background: [],
  });
  const shown = visibleLine(lines);
  const [inset, setInset] = useState(0);
  const [clear, setClear] = useState<HTMLElement | null>(null);
  const counter = useRef(0);
  const seenBackgroundKeys = useRef(new Set<string>());
  const deferred = useRef<{ id: number; cancel: () => void } | null>(null);
  const queued = useRef<Shown | null>(null);
  const anchor = useRef<HTMLSpanElement>(null);
  // A line closes only itself: an action that posts its own outcome (Retry
  // that succeeds with "… · Undo") must not be closed by the line it replaced.
  const dismissLine = useCallback((id?: number) => {
    if (queued.current?.id === id) queued.current = null;
    let next: Shown | null = null;
    if (deferred.current && (id === undefined || deferred.current.id === id)) {
      deferred.current.cancel();
      deferred.current = null;
      if (id !== undefined) next = queued.current;
      queued.current = null;
    }
    setLines((current) => {
      const target = id ?? visibleLine(current)?.id;
      if (target === undefined) return current;
      if (current.foreground?.id === target)
        return { ...current, foreground: next };
      if (current.background.some((line) => line.id === target))
        return {
          ...current,
          background: current.background.filter((line) => line.id !== target),
        };
      return current;
    });
  }, []);
  const dismiss = useCallback(() => dismissLine(), [dismissLine]);
  const show = useCallback(
    (message: StatusLineMessage, retry?: { id: number; action: string }) => {
      if (typeof message.whenIdle === "object") {
        const { key } = message.whenIdle;
        if (seenBackgroundKeys.current.has(key)) return;
        seenBackgroundKeys.current.add(key);
      }
      const id = ++counter.current;
      const next: Shown = {
        ...message,
        id,
        ...(retry && { failedAction: retry.action }),
      };
      if (deferred.current && !retry && !message.whenIdle) {
        // Keep the pending send reachable while other views report their actions.
        if (message.deferred) message.deferred.cancel();
        else queued.current = next;
        return () => dismissLine(id);
      }
      if (message.deferred && !retry)
        deferred.current = { id, cancel: message.deferred.cancel };
      setLines((current) => {
        if (retry && visibleLine(current)?.id !== retry.id) return current;
        if (message.whenIdle)
          return { ...current, background: [...current.background, next] };
        return { ...current, foreground: next };
      });
      return () => dismissLine(id);
    },
    [dismissLine],
  );
  const region = useMemo(
    () => ({ show, dismiss, setInset, setAbove: setClear }),
    [show, dismiss],
  );
  return (
    <StatusLineContext value={region}>
      {children}
      <span ref={anchor} hidden data-slot="status-line-anchor" />
      <Presence>
        {shown && (
          <LineSlot
            key="slot"
            shown={shown}
            anchor={anchor}
            host={host}
            inset={inset}
            clear={clear}
            inside={inside}
            show={show}
            dismiss={dismissLine}
          />
        )}
      </Presence>
    </StatusLineContext>
  );
}

/** The element the line centres on: the region's parent element. */
function hostOf(anchor: HTMLElement | null): HTMLElement | null {
  let host = anchor?.parentElement ?? null;
  // A `display: contents` wrapper has no box of its own.
  while (host && getComputedStyle(host).display === "contents")
    host = host.parentElement;
  return host;
}

type LineProps = {
  shown: Shown;
  anchor: React.RefObject<HTMLSpanElement | null>;
  host: React.RefObject<HTMLElement | null> | undefined;
  show: (
    message: StatusLineMessage,
    retry: { id: number; action: string },
  ) => void;
  dismiss: (id: number) => void;
};

/**
 * Where the line sits, and how it comes and goes. The slot stays while the
 * line is open: it rises from a soft blur and leaves in 150ms. A following
 * outcome swaps the words inside it (they crossfade) rather than stacking a
 * second line. While it leaves it cannot be pressed.
 */
function LineSlot({
  inset,
  clear,
  inside,
  ...props
}: LineProps & { inset: number; clear: HTMLElement | null; inside: boolean }) {
  const { shown, anchor, host: hostRef } = props;
  const present = useIsPresent();
  const prompt = use(StatusLineClearanceContext)?.prompt;
  const slotRef = useRef<HTMLDivElement>(null);
  const returnToRef = useRef<HTMLElement | null>(null);
  const [box, setBox] = useState<{
    left: number;
    bottom: number;
    width: number;
  } | null>(null);
  useLayoutEffect(() => {
    if (inside) return;
    const host = hostRef?.current ?? hostOf(anchor.current);
    const slot = slotRef.current;
    if (!host || !slot) return;
    const measure = () => {
      // Over an element the line clears (a Chat's tray) it sits on that
      // element's top edge and centre; else on the pane's bottom edge.
      const rect = (clear ?? host).getBoundingClientRect();
      const left = rect.left + rect.width / 2;
      const width = Math.min(480, Math.max(0, rect.width - 16));
      let bottom = (clear ? rect.top : rect.bottom - inset) - 8;
      if (prompt) {
        const obstacle = prompt.getBoundingClientRect();
        const line = slot.getBoundingClientRect();
        const halfWidth = Math.min(width, line.width) / 2;
        // Keep the pane's centre and lift only an intersecting outcome.
        if (
          left + halfWidth > obstacle.left - 8 &&
          left - halfWidth < obstacle.right + 8 &&
          bottom > obstacle.top - 8 &&
          bottom - line.height < obstacle.bottom + 8
        ) {
          bottom = obstacle.top - 8;
        }
      }
      setBox({ left, bottom: window.innerHeight - bottom, width });
    };
    measure();
    const observer =
      typeof ResizeObserver === "undefined"
        ? null
        : new ResizeObserver(measure);
    observer?.observe(host);
    if (clear) observer?.observe(clear);
    if (prompt) {
      observer?.observe(prompt);
      observer?.observe(slot);
    }
    window.addEventListener("resize", measure);
    return () => {
      observer?.disconnect();
      window.removeEventListener("resize", measure);
    };
  }, [anchor, hostRef, clear, inset, inside, prompt]);
  const line = (
    <div
      ref={slotRef}
      className="ui-status-line-slot"
      data-inside={inside || undefined}
      inert={!present}
      style={
        inside
          ? undefined
          : box
            ? {
                left: box.left,
                bottom: box.bottom,
                maxWidth: box.width,
              }
            : { visibility: "hidden" }
      }
    >
      <Appear rise="overlay">
        <div className="ui-status-line">
          <Presence initial={false}>
            <FloatingLine key={shown.id} {...props} returnToRef={returnToRef} />
          </Presence>
        </div>
      </Appear>
    </div>
  );
  return inside ? line : createPortal(line, document.body);
}

function FloatingLine({
  shown,
  anchor,
  host: hostRef,
  show,
  dismiss,
  returnToRef,
}: LineProps & { returnToRef: React.RefObject<HTMLElement | null> }) {
  const { id } = shown;
  const present = useIsPresent();
  const dismissSelf = useCallback(() => dismiss(id), [dismiss, id]);
  const error = shown.tone === "error";
  const action: StatusLineAction | undefined = shown.undo
    ? { label: "Undo", run: shown.undo }
    : shown.action;
  const lifetime =
    shown.deferred?.ms ??
    (error
      ? null
      : shown.undo ||
          action?.label === "Undo" ||
          shown.secondaryAction?.label === "Undo"
        ? STATUS_LINE_TIMINGS.undo
        : STATUS_LINE_TIMINGS.plain);
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const [running, setRunning] = useState<"primary" | "secondary" | null>(null);
  const paused = hovered || focused || running !== null;
  const actionRef = useRef<HTMLButtonElement>(null);
  const lineRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!shown.keyboardUndo || !shown.undo || !present) return;
    function handleUndo(event: KeyboardEvent) {
      const target = event.target;
      if (
        event.defaultPrevented ||
        event.repeat ||
        event.shiftKey ||
        event.altKey ||
        !(event.metaKey || event.ctrlKey) ||
        event.key.toLowerCase() !== "z" ||
        (target instanceof Element &&
          target.closest("input, textarea, select, [contenteditable]"))
      )
        return;
      const action = actionRef.current;
      if (!action || action.disabled) return;
      event.preventDefault();
      action.click();
    }
    window.addEventListener("keydown", handleUndo);
    return () => window.removeEventListener("keydown", handleUndo);
  }, [present, shown.keyboardUndo, shown.undo]);
  // Where focus goes when the person closes the line from inside it.
  useLayoutEffect(() => {
    const active = document.activeElement;
    if (
      active instanceof HTMLElement &&
      active !== document.body &&
      !active.closest('[data-slot="status-line"]')
    )
      returnToRef.current = active;
  }, [returnToRef]);
  /** Dismisses, keeping keyboard focus in the pane rather than on the page. */
  const close = useCallback(() => {
    const active = document.activeElement;
    const lost =
      !active ||
      active === document.body ||
      Boolean(lineRef.current?.contains(active));
    shown.onDismiss?.();
    dismissSelf();
    if (!lost) return;
    // Back to what had focus, if it is still in this pane; else the pane.
    const host = hostRef?.current ?? hostOf(anchor.current);
    const target =
      returnToRef.current?.isConnected && host?.contains(returnToRef.current)
        ? returnToRef.current
        : host?.closest<HTMLElement>("[tabindex]");
    target?.focus({ preventScroll: true });
  }, [dismissSelf, anchor, hostRef, returnToRef, shown]);

  // Remaining time survives pauses: hovering at 3s of 4s leaves 1s after.
  const remaining = useRef<number | null>(lifetime);
  useEffect(() => {
    if (!present || paused || remaining.current === null) return;
    const started = Date.now();
    const timer = window.setTimeout(() => {
      try {
        shown.deferred?.expire();
      } finally {
        dismissSelf();
      }
    }, remaining.current);
    return () => {
      window.clearTimeout(timer);
      if (remaining.current !== null)
        remaining.current = Math.max(
          0,
          remaining.current - (Date.now() - started),
        );
    };
  }, [paused, present, dismissSelf, shown.deferred]);

  // A failure that needs an answer takes focus: its action, else Dismiss.
  useEffect(() => {
    if (!shown.focusAction) return;
    (
      actionRef.current ??
      lineRef.current?.querySelector<HTMLButtonElement>("button")
    )?.focus();
  }, [shown.focusAction]);

  // The line waits for the action on purpose: a failed Undo replaces it with
  // "Couldn't undo…" (and Retry), so closing it at the click would flash it away
  // and back. It fades in --dur-exit once the action has succeeded.
  async function act(action: StatusLineAction, slot: "primary" | "secondary") {
    setRunning(slot);
    try {
      await action.run();
      close();
    } catch (reason) {
      const failedAction = shown.failedAction ?? action.label.toLowerCase();
      const failure = describeFailure(reason, failedAction);
      show(
        {
          tone: "error",
          message: `${failure.title}. ${failure.sentence}`,
          details: failure.details,
          focusAction:
            lineRef.current?.contains(document.activeElement) ?? false,
          ...(failure.action === "retry" && {
            action: { label: "Retry", run: action.run },
          }),
        },
        { id, action: failedAction },
      );
    } finally {
      setRunning(null);
    }
  }

  return (
    <m.div
      ref={lineRef}
      data-slot="status-line"
      data-tone={error ? "error" : undefined}
      role={error ? "alert" : "status"}
      className="ui-status-line-body"
      inert={!present}
      initial={{ opacity: 0 }}
      animate={{ opacity: 1, transition: enterTransition() }}
      exit={{ opacity: 0, transition: exitTransition() }}
      onPointerEnter={() => setHovered(true)}
      onPointerLeave={() => setHovered(false)}
      onFocus={() => setFocused(true)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget as Node | null))
          setFocused(false);
      }}
      onKeyDown={(event) => {
        // A portaled Details popover owns its keys, even though React bubbles
        // them through this line. Only keys from the line itself dismiss it.
        if (
          event.defaultPrevented ||
          !event.currentTarget.contains(event.target as Node)
        )
          return;
        if (event.key === "Escape") {
          event.stopPropagation();
          close();
        }
      }}
    >
      <span aria-hidden="true" className="ui-status-line-icon">
        {shown.icon ?? (
          <StatusDot tone={error ? "attention" : "neutral"} size={10} />
        )}
      </span>
      <span
        className="ui-status-line-message"
        style={shown.wrap ? { whiteSpace: "normal" } : undefined}
      >
        {shown.message}
      </span>
      {shown.details && (
        <FailureDetails
          details={shown.details}
          variant="popover"
          {...(shown.wrap && { popoverAnchor: lineRef })}
        />
      )}
      {action && (
        <Button
          ref={actionRef}
          variant="ghost"
          size="sm"
          busy={running === "primary"}
          disabled={running === "secondary"}
          onClick={() => void act(action, "primary")}
        >
          {action.label}
        </Button>
      )}
      {shown.secondaryAction && (
        <Button
          variant="ghost"
          size="sm"
          busy={running === "secondary"}
          disabled={running === "primary"}
          onClick={() => {
            if (shown.secondaryAction)
              void act(shown.secondaryAction, "secondary");
          }}
        >
          {shown.secondaryAction.label}
        </Button>
      )}
      <IconButton label="Dismiss" onClick={close}>
        <DesktopIcon name="X" />
      </IconButton>
    </m.div>
  );
}
