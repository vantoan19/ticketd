import {
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
} from "react";
import { ArrowLeft, LoaderCircle } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import {
  PopoverFooter,
  PopoverFooterRow,
} from "@/components/ui/popover-footer";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { StatusDot } from "@/components/ui/status-dot";
import { useIsMobile } from "@/hooks/use-mobile";
import { SyncStatusIndicator } from "./SyncStatusParts";
import type {
  SyncStatusCard,
  SyncStatusGroup,
  SyncStatusLink,
  SyncStatusRow,
  SyncStatusTone,
} from "./sync-status-model";
import "./sync-status-popup.css";

const OPEN_DELAY = 150;
const CLOSE_DELAY = 80;
const GUTTER = 12;
const CARD_GAP = 8;

function describeStatus(rows: readonly SyncStatusRow[]): {
  label: string;
  tone: SyncStatusTone;
  busy: boolean;
} {
  const busy = rows.some((row) => row.busy);
  const attention = rows.filter((row) => row.urgency === "attention").length;
  if (attention > 0)
    return {
      label:
        attention === 1 ? "1 thing needs you" : `${attention} things need you`,
      tone: "attention",
      busy,
    };
  if (rows.some((row) => row.urgency === "offline"))
    return { label: "Offline", tone: "neutral", busy };
  if (busy) return { label: "Syncing…", tone: "positive", busy };
  if (rows.some((row) => row.urgency === "pending"))
    return { label: "Changes waiting", tone: "neutral", busy };
  if (rows.some((row) => row.urgency === "slowed"))
    return { label: "Slowed down", tone: "neutral", busy };
  if (rows.length === 0 || rows.some((row) => row.urgency === "setup"))
    return { label: "Not syncing yet", tone: "neutral", busy };
  return { label: "Everything is synced", tone: "positive", busy };
}

function isInside(node: HTMLElement | null, target: EventTarget | null) {
  return target instanceof Node && node?.contains(target);
}

function placeCard(popup: HTMLElement, row: HTMLElement, card: HTMLElement) {
  const panel = popup.getBoundingClientRect();
  const anchor = row.getBoundingClientRect();
  const width = card.offsetWidth;
  const height = card.offsetHeight;
  const right = panel.right + CARD_GAP + width <= window.innerWidth - GUTTER;
  const left = panel.left - CARD_GAP - width >= GUTTER;
  const placement = right ? "right" : left ? "left" : "over";
  card.dataset.placement = placement;
  const maxTop = window.innerHeight - height - GUTTER;
  const top = Math.max(
    GUTTER,
    Math.min(placement === "over" ? panel.top : anchor.top, maxTop),
  );
  card.style.top = `${top - panel.top}px`;
}

export function SyncStatusPopup({
  groups,
  links,
  onOpenChange,
}: {
  groups: readonly SyncStatusGroup[];
  links: readonly SyncStatusLink[];
  onOpenChange?: (open: boolean) => void;
}) {
  const narrow = useIsMobile();
  const [open, setOpen] = useState(false);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [focusId, setFocusId] = useState<string | null>(null);
  const headingId = useId();
  const cardId = useId();
  const popup = useRef<HTMLDivElement>(null);
  const card = useRef<HTMLElement>(null);
  const buttons = useRef(new Map<string, HTMLButtonElement>());
  const rowOfRemovedAction = useRef<HTMLElement | null>(null);
  const trackRowAction = useCallback((button: HTMLButtonElement | null) => {
    if (!button) return;
    return () => {
      // Remember the row before removing its focused action clears focus.
      if (document.activeElement === button)
        rowOfRemovedAction.current = button.closest<HTMLElement>(
          "[data-sync-status-row]",
        );
    };
  }, []);
  const timer = useRef<number | undefined>(undefined);
  const pointerRow = useRef<string | null>(null);
  const pointerCard = useRef(false);
  const keyboardOwnsCard = useRef(false);
  const pointerPress = useRef<{
    id: number;
    touch: boolean;
    button: HTMLButtonElement;
  } | null>(null);
  const returnFocus = useRef<string | null>(null);
  const enterFocus = useRef(false);
  const rows = groups.flatMap(({ rows }) => rows);
  const { label, tone, busy } = describeStatus(rows);
  const active = rows.find((row) => row.id === activeId && row.card);
  const focused = rows.find((row) => row.id === focusId) ?? rows[0];

  useEffect(() => () => window.clearTimeout(timer.current), []);

  useEffect(() => {
    if (!open) return;
    function clearPress() {
      pointerPress.current = null;
    }
    function endPress(event: PointerEvent) {
      const press = pointerPress.current;
      if (!press || press.id !== event.pointerId) return;
      if (event.type === "pointercancel" || !press.touch) {
        clearPress();
        return;
      }
      // A tap can still synthesize focus and click after the touch release.
      const target = press.button.hasPointerCapture?.(press.id)
        ? document.elementFromPoint(event.clientX, event.clientY)
        : event.target;
      if (!isInside(press.button, target)) clearPress();
    }
    window.addEventListener("pointerup", endPress, true);
    window.addEventListener("pointercancel", endPress, true);
    window.addEventListener("keydown", clearPress, true);
    window.addEventListener("blur", clearPress);
    return () => {
      window.removeEventListener("pointerup", endPress, true);
      window.removeEventListener("pointercancel", endPress, true);
      window.removeEventListener("keydown", clearPress, true);
      window.removeEventListener("blur", clearPress);
    };
  }, [open]);

  useLayoutEffect(() => {
    const row = rowOfRemovedAction.current;
    rowOfRemovedAction.current = null;
    if (open && row?.isConnected && document.activeElement === document.body) {
      const id = row.dataset.syncStatusRow;
      if (id) buttons.current.get(id)?.focus();
    }
  });

  function cancelTimer() {
    window.clearTimeout(timer.current);
  }

  function schedule(action: () => void, delay: number) {
    cancelTimer();
    if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches)
      action();
    else timer.current = window.setTimeout(action, delay);
  }

  function toggle(next: boolean) {
    cancelTimer();
    if (!next) {
      setActiveId(null);
      setFocusId(null);
      pointerRow.current = null;
      pointerCard.current = false;
      pointerPress.current = null;
      enterFocus.current = false;
      returnFocus.current = null;
      keyboardOwnsCard.current = false;
    }
    setOpen(next);
    onOpenChange?.(next);
  }

  function focusCard() {
    const panel = card.current;
    if (!panel) return;
    const firstAction = panel.querySelector<HTMLElement>(
      'button:not([disabled]):not([tabindex="-1"])',
    );
    (firstAction ?? panel).focus();
  }

  function enterCard(row: SyncStatusRow) {
    if (!row.card) return;
    cancelTimer();
    keyboardOwnsCard.current = true;
    setFocusId(row.id);
    if (active?.id === row.id) focusCard();
    else {
      enterFocus.current = true;
      setActiveId(row.id);
    }
  }

  function leaveCard() {
    cancelTimer();
    returnFocus.current = active?.id ?? focused?.id ?? null;
    keyboardOwnsCard.current = false;
    setActiveId(null);
  }

  useLayoutEffect(() => {
    const outer = popup.current;
    const panel = card.current;
    if (!activeId && returnFocus.current) {
      (buttons.current.get(returnFocus.current) ?? outer)?.focus();
      returnFocus.current = null;
    }
    if (narrow) {
      if (panel && !isInside(panel, document.activeElement)) focusCard();
      enterFocus.current = false;
      return;
    }
    const row = activeId && buttons.current.get(activeId);
    if (!outer || !panel || !row) return;
    const place = () => placeCard(outer, row, panel);
    place();
    // Radix positions its own wrapper after the child is mounted.
    const frame = window.requestAnimationFrame(place);
    const resize =
      typeof ResizeObserver === "function" ? new ResizeObserver(place) : null;
    resize?.observe(outer);
    resize?.observe(panel);
    window.addEventListener("resize", place);
    outer.addEventListener("scroll", place, true);
    if (enterFocus.current) {
      enterFocus.current = false;
      focusCard();
    }
    return () => {
      window.cancelAnimationFrame(frame);
      resize?.disconnect();
      window.removeEventListener("resize", place);
      outer.removeEventListener("scroll", place, true);
    };
  }, [activeId, narrow]);

  function pointerLeavesSurfaces(target: EventTarget | null) {
    if (isInside(card.current, target)) return;
    schedule(() => {
      if (!keyboardOwnsCard.current && !pointerCard.current) setActiveId(null);
    }, CLOSE_DELAY);
  }

  function handleKeys(event: KeyboardEvent<HTMLDivElement>) {
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey)
      return;
    if (isInside(card.current, event.target)) {
      if (event.key === "ArrowLeft") {
        event.preventDefault();
        leaveCard();
      }
      return;
    }
    const rowId =
      event.target instanceof Element
        ? event.target.closest<HTMLElement>("[data-sync-status-row]")?.dataset
            .syncStatusRow
        : undefined;
    const row = rows.find(({ id }) => id === rowId);
    if (event.key === "ArrowRight" && row?.card) {
      event.preventDefault();
      enterCard(row);
    } else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
      const index = row ? rows.indexOf(row) : event.key === "ArrowUp" ? 0 : -1;
      const next =
        rows[
          (index + (event.key === "ArrowUp" ? -1 : 1) + rows.length) %
            rows.length
        ];
      if (next) {
        event.preventDefault();
        buttons.current.get(next.id)?.focus();
      }
    }
  }

  return (
    <Popover open={open} onOpenChange={toggle} modal={narrow}>
      <PopoverTrigger asChild>
        <IconButton
          data-sync-status-trigger=""
          data-sidebar-dismiss="false"
          size="icon-compact"
          label={`Sync status: ${label}`}
        >
          <span className="sync-status-glyph" data-spinning={busy || undefined}>
            <DesktopIcon name="RefreshCw" />
          </span>
          <StatusDot tone={tone} size={6} />
        </IconButton>
      </PopoverTrigger>
      <PopoverContent
        ref={popup}
        side={narrow ? "top" : "right"}
        align="end"
        sideOffset={8}
        collisionPadding={GUTTER}
        collisionBoundary={[]}
        variant="status"
        data-sidebar-dismiss="false"
        aria-labelledby={headingId}
        onKeyDown={handleKeys}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          popup.current?.focus();
          // The card opens on the first problem from the top. A narrow window
          // keeps the list, which the card would cover.
          const problem = rows.find(
            (row) => row.urgency === "attention" && row.card,
          );
          if (!narrow && problem) setActiveId(problem.id);
        }}
        onEscapeKeyDown={(event) => {
          if (!isInside(card.current, document.activeElement)) return;
          event.preventDefault();
          leaveCard();
        }}
      >
        <div
          className="sync-status-panel"
          // Kept in layout under a narrow card, so the card sits where the list began.
          data-covered={(narrow && !!active) || undefined}
          aria-hidden={(narrow && !!active) || undefined}
          inert={narrow && !!active}
        >
          <header className="sync-status-header">
            {label === "Syncing…" ? (
              <LoaderCircle size={14} aria-hidden="true" data-spinning="" />
            ) : (
              <StatusDot tone={tone} />
            )}
            <h2 id={headingId} aria-live="polite">
              {label}
            </h2>
          </header>
          <div className="sync-status-groups">
            {groups.map((group) => (
              <section key={group.id} aria-label={group.label}>
                <h3>{group.label}</h3>
                {group.action && (
                  <Button
                    type="button"
                    variant="ghost"
                    size="compact"
                    onClick={group.action.onClick}
                    disabled={group.action.disabled}
                  >
                    <DesktopIcon name="RefreshCw" size="inherit" />
                    {group.action.label}
                  </Button>
                )}
                {group.rows.map((row) => {
                  const detailId = `${cardId}-${row.id}-detail`;
                  const action = row.action;
                  const isTextAction = action?.kind === "text";
                  return (
                    <div
                      key={row.id}
                      className="sync-status-row"
                      data-sync-status-row={row.id}
                      data-active={active?.id === row.id || undefined}
                      onPointerEnter={(event) => {
                        if (narrow || event.pointerType === "touch") return;
                        pointerRow.current = row.id;
                        if (isInside(card.current, document.activeElement))
                          return;
                        if (active?.id === row.id) cancelTimer();
                        else
                          schedule(
                            () => setActiveId(row.card ? row.id : null),
                            OPEN_DELAY,
                          );
                      }}
                      onPointerLeave={(event) => {
                        if (narrow || event.pointerType === "touch") return;
                        pointerRow.current = null;
                        pointerLeavesSurfaces(event.relatedTarget);
                      }}
                      onBlur={(event) => {
                        if (
                          isInside(event.currentTarget, event.relatedTarget) ||
                          isInside(card.current, event.relatedTarget)
                        )
                          return;
                        keyboardOwnsCard.current = false;
                        if (!pointerRow.current && !pointerCard.current)
                          setActiveId(null);
                      }}
                    >
                      <button
                        type="button"
                        ref={(element) => {
                          if (element) buttons.current.set(row.id, element);
                          else buttons.current.delete(row.id);
                        }}
                        className="sync-status-row-button"
                        data-sidebar-dismiss={
                          !row.card && action?.closeOnSelect ? true : undefined
                        }
                        aria-label={row.name}
                        aria-describedby={
                          row.detail != null ? detailId : undefined
                        }
                        aria-expanded={row.card && active?.id === row.id}
                        aria-controls={
                          active?.id === row.id ? cardId : undefined
                        }
                        tabIndex={focused?.id === row.id ? 0 : -1}
                        onPointerDown={(event) => {
                          if (event.button !== 0 || !event.isPrimary) return;
                          pointerPress.current = {
                            id: event.pointerId,
                            touch: event.pointerType === "touch",
                            button: event.currentTarget,
                          };
                        }}
                        onFocus={(event) => {
                          setFocusId(row.id);
                          if (
                            pointerPress.current?.button ===
                              event.currentTarget ||
                            returnFocus.current ||
                            narrow
                          )
                            return;
                          cancelTimer();
                          keyboardOwnsCard.current = true;
                          setActiveId(row.card ? row.id : null);
                        }}
                        onClick={(event) => {
                          const press = pointerPress.current;
                          const pressed = press?.button === event.currentTarget;
                          if (pressed) pointerPress.current = null;
                          if (!row.card) {
                            if (action && !action.disabled && !row.busy) {
                              if (action.closeOnSelect) toggle(false);
                              action.onClick();
                            }
                          } else if (
                            narrow ||
                            event.detail === 0 ||
                            (pressed && press.touch)
                          )
                            enterCard(row);
                          else {
                            cancelTimer();
                            setActiveId(row.id);
                          }
                        }}
                      >
                        <span className="sync-status-icon" aria-hidden="true">
                          {row.icon}
                        </span>
                        <span
                          className="sync-status-name"
                          data-placeholder={row.placeholder || undefined}
                        >
                          {row.name}
                        </span>
                        {row.detail != null && (
                          <span
                            id={detailId}
                            className="sync-status-row-detail"
                          >
                            <SyncStatusIndicator
                              tone={row.tone}
                              busy={row.busy}
                            >
                              {row.detail}
                            </SyncStatusIndicator>
                          </span>
                        )}
                      </button>
                      {action && !row.busy && (
                        <span className="sync-status-row-action">
                          <Button
                            ref={trackRowAction}
                            variant={
                              isTextAction ? "ghost-foreground" : "ghost"
                            }
                            size={
                              isTextAction ? "compact-caption" : "icon-compact"
                            }
                            aria-label={action.label}
                            data-sidebar-dismiss={
                              action.closeOnSelect || undefined
                            }
                            disabled={action.disabled}
                            onClick={() => {
                              if (action.closeOnSelect) toggle(false);
                              action.onClick();
                            }}
                          >
                            {isTextAction
                              ? action.label
                              : (action.icon ?? (
                                  <DesktopIcon
                                    name="RefreshCw"
                                    size="inherit"
                                  />
                                ))}
                          </Button>
                        </span>
                      )}
                    </div>
                  );
                })}
              </section>
            ))}
          </div>
          <StatusLinks links={links} close={() => toggle(false)} />
        </div>
        {active?.card && (
          <section
            id={cardId}
            ref={card}
            tabIndex={-1}
            aria-label={`${active.name} details`}
            className="sync-status-card"
            data-narrow={narrow || undefined}
            onPointerEnter={(event) => {
              if (event.pointerType === "touch") return;
              pointerCard.current = true;
              cancelTimer();
            }}
            onPointerLeave={(event) => {
              if (event.pointerType === "touch") return;
              pointerCard.current = false;
              if (
                !isInside(
                  buttons.current.get(active.id)?.parentElement ?? null,
                  event.relatedTarget,
                )
              )
                pointerLeavesSurfaces(event.relatedTarget);
            }}
            onBlur={(event) => {
              if (isInside(event.currentTarget, event.relatedTarget)) return;
              keyboardOwnsCard.current = false;
              if (
                !pointerCard.current &&
                !pointerRow.current &&
                !returnFocus.current
              )
                setActiveId(null);
            }}
          >
            <div className="sync-status-card-surface">
              <div className="sync-status-card-body">
                <header>
                  <div className="sync-status-card-title">
                    <span className="sync-status-card-back">
                      <IconButton
                        label="Back to sync status"
                        size="icon-card"
                        tabIndex={narrow ? undefined : -1}
                        onClick={leaveCard}
                      >
                        <ArrowLeft aria-hidden="true" />
                      </IconButton>
                    </span>
                    <span className="sync-status-icon" aria-hidden="true">
                      {active.icon}
                    </span>
                    <h3>{active.name}</h3>
                    {active.card.plan}
                  </div>
                  {active.card.status != null && (
                    <div className="sync-status-card-status">
                      {active.card.status}
                    </div>
                  )}
                </header>
                {active.card.description != null && (
                  <p className="sync-status-card-description">
                    {active.card.description}
                  </p>
                )}
                {active.card.children}
                {!!active.card.facts?.length && (
                  <dl className="sync-status-card-facts">
                    {active.card.facts.map(({ label, value }) => (
                      <div key={label}>
                        <dt>{label}</dt>
                        <dd>{value}</dd>
                      </div>
                    ))}
                  </dl>
                )}
              </div>
              {active.card.primary ? (
                <CardActionFooter
                  primary={active.card.primary}
                  links={active.card.links ?? []}
                  close={() => toggle(false)}
                />
              ) : (
                <StatusLinks
                  variant="card"
                  links={active.card.links ?? []}
                  close={() => toggle(false)}
                />
              )}
            </div>
          </section>
        )}
      </PopoverContent>
    </Popover>
  );
}

function CardActionFooter({
  primary,
  links,
  close,
}: {
  primary: NonNullable<SyncStatusCard["primary"]>;
  links: readonly SyncStatusLink[];
  close: () => void;
}) {
  return (
    <PopoverFooter
      leading={
        links.length > 0 &&
        links.map((link) => {
          const {
            label,
            onClick,
            closeOnSelect = true,
            disabled,
            busy,
            icon,
          } = link;
          const props = {
            disabled,
            "data-sidebar-dismiss": closeOnSelect || undefined,
            onClick: () => {
              if (closeOnSelect) close();
              onClick();
            },
          };
          if (links.length === 1 && !icon) {
            return (
              <Button
                key={label}
                type="button"
                variant="link"
                size="inline"
                {...props}
              >
                {label}
              </Button>
            );
          }
          const glyph = link.external ? "ExternalLink" : "Settings";
          return (
            <IconButton
              key={label}
              type="button"
              label={label}
              size="icon-compact"
              tooltipSide="top"
              busy={busy ?? false}
              {...props}
            >
              {icon ?? <DesktopIcon name={glyph} size="inherit" />}
            </IconButton>
          );
        })
      }
      trailing={
        <Button
          type="button"
          size="compact"
          busy={primary.busy ?? false}
          disabled={primary.disabled}
          data-sidebar-dismiss={primary.closeOnSelect || undefined}
          onClick={() => {
            if (primary.closeOnSelect) close();
            primary.onClick();
          }}
        >
          {primary.icon}
          {primary.label}
        </Button>
      }
    />
  );
}

function StatusLinks({
  variant = "default",
  links,
  close,
}: {
  variant?: "default" | "card";
  links: readonly SyncStatusLink[];
  close: () => void;
}) {
  if (links.length === 0) return null;
  return (
    <PopoverFooter variant={variant}>
      {links.map(
        ({ label, onClick, closeOnSelect = true, external, disabled }) => (
          <PopoverFooterRow
            key={label}
            {...(external !== undefined && { external })}
            {...(disabled !== undefined && { disabled })}
            data-sidebar-dismiss={closeOnSelect || undefined}
            onClick={() => {
              if (closeOnSelect) close();
              onClick();
            }}
          >
            {label}
          </PopoverFooterRow>
        ),
      )}
    </PopoverFooter>
  );
}
