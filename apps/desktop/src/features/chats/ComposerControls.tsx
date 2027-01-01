import {
  useCallback,
  useEffect,
  useId,
  useImperativeHandle,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
} from "react";
import {
  Check,
  ChevronDown,
  ChevronRight,
  Clock,
  RefreshCw,
  Search,
  Shield,
  ShieldOff,
  X,
} from "@/lib/icons";
import { RadioGroup } from "radix-ui";
import { composerMenuOffset } from "@/features/chats/composer-overlays";
import { useAgentChat } from "@/features/chats/agent-chat-context";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Spinner } from "@/components/ui/spinner";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { StatusDot } from "@/components/ui/status-dot";
import { Tooltip } from "@/components/ui/tooltip";
import { shortcutLabel } from "@/lib/shortcuts";
import { useWaitingDelay } from "@/lib/waiting";
import type {
  ChatState,
  HarnessOptions,
  HarnessSetting,
  HarnessStatus,
  SettingOption,
} from "@/features/chats/client";
import {
  changeHeld,
  changePending,
  shownOf,
  effortBars,
  labelOf,
  type PickerOpeners,
  type Setting,
} from "@/features/chats/composer-settings";
import { EffortSlider, type EffortStop } from "@/features/chats/EffortSlider";
import { FullAccessConfirm } from "@/features/chats/FullAccessConfirm";
import { HarnessMark } from "@/features/chats/HarnessMark";
import {
  useHarnessOptions,
  useHarnessTarget,
} from "@/features/chats/harness-store";
import type { HandoverParty } from "@/features/chats/handover/party";
import {
  useHandoverChoices,
  useHandoverPick,
  type HandoverPick,
  type HandoverSettings,
} from "@/features/chats/handover/use-handover";
import { useCompactChatPicker } from "@/features/chats/compact-picker";
import {
  effortsOf,
  modelOf,
  startOf,
  useHarnessPickerShortcut,
  withModel,
  type Pick,
} from "@/features/chats/harness-selection";
import type { PickerUsageSummary } from "@/features/chats/picker-usage";

/** Rising bars, 2px wide on a 4px pitch, in whole pixels up to 12px. */
export function EffortGlyph({
  count,
  filled,
}: {
  count: number;
  filled: number;
}) {
  const width = 4 * count - 2;
  const left = (16 - width) / 2;
  const step = Math.max(1, Math.round(6 / Math.max(count - 1, 1)));
  return (
    <svg
      className="effort-glyph"
      width={16}
      height={16}
      viewBox="0 0 16 16"
      aria-hidden="true"
    >
      {Array.from({ length: count }, (_, index) => {
        const height = 12 - (count - 1 - index) * step;
        return (
          <rect
            key={index}
            data-on={index < filled ? "" : undefined}
            x={left + index * 4}
            y={14 - height}
            width={2}
            height={height}
          />
        );
      })}
    </svg>
  );
}

// ticketd holds a change made during a turn until the turn ends, so whatever the
// harness's own timing, it applies from the person's next message.
const NEXT_MESSAGE = "Applies from your next message.";
const squash = (text: string) => text.toLowerCase().replace(/[^a-z0-9]/g, "");
/** The stop that leaves effort to the harness when it names no default. */
const OWN = "";
/** Rows shown before "More models": the default, the current one, then the harness's order. */
const SHORT_LIST = 6;

/** "Default (recommended)" reads as "Default" in the trigger; the menu says it all. */
const shortName = (label: string) => label.replace(/\s*\([^)]*\)$/, "");

/** The model a row names for the trigger; empty when it only says "Default". */
function modelNameOf(option: ModelRow) {
  const name = option.runs_as ?? shortName(option.label);
  return squash(name) === "default" ? "" : name;
}

/** One harness as the picker's rail shows it. */
export type PickerHarness = {
  id: string;
  markId?: string | undefined;
  name: string;
  status?: HarnessStatus["status"] | undefined;
  /** The one word said when it isn't ready ("Not signed in"). */
  word?: string | null;
  ready: boolean;
};

const pickerHarness = (status: HarnessStatus): PickerHarness => ({
  id: status.id,
  markId: status.mark_id,
  name: status.name,
  status: status.status,
  word: status.word?.word ?? null,
  ready: status.usable,
});

type ModelRow = SettingOption & { runs_as?: string | null | undefined };

/**
 * A row as the list names it: an alias row by the model it runs ("Opus 5.5"),
 * and no description that only repeats the name (LIVE-10). Only the harness's
 * default is tagged Default, once: a default that names no model reads
 * "Default" and needs no tag (LIVE2-4).
 */
function rowOf(option: ModelRow) {
  const name =
    option.runs_as ??
    (option.is_default ? shortName(option.label) : option.label);
  return {
    name,
    tagged: option.is_default && squash(name) !== "default",
  };
}

function dedupeAliased(models: ModelRow[], current: string | null): ModelRow[] {
  const aliased = new Set(
    models.flatMap((option) => (option.runs_as ? [option.runs_as] : [])),
  );
  return models.filter(
    (option) =>
      option.id === current || option.runs_as || !aliased.has(option.label),
  );
}

/**
 * The rows the list shows: a row that only repeats what an alias runs is
 * hidden, and past six only the default, the current one and the first others
 * in the harness's order show until "More models".
 */
function shortList(
  models: ModelRow[],
  current: string | null,
  all: boolean,
): { rows: ModelRow[]; more: number; total: number } {
  const rows = dedupeAliased(models, current);
  if (all || rows.length <= SHORT_LIST) {
    return { rows, more: 0, total: rows.length };
  }
  const kept = new Set(
    rows
      .filter((option) => option.is_default || option.id === current)
      .map((option) => option.id),
  );
  for (const option of rows) {
    if (kept.size >= SHORT_LIST) break;
    kept.add(option.id);
  }
  const shown = rows.filter((option) => kept.has(option.id));
  return { rows: shown, more: rows.length - shown.length, total: rows.length };
}

function highlightMatch(name: string, query: string): ReactNode {
  const needle = query.trim();
  if (!needle) return name;
  const index = name.toLowerCase().indexOf(needle.toLowerCase());
  if (index === -1) return name;
  return (
    <>
      {name.slice(0, index)}
      <strong>{name.slice(index, index + needle.length)}</strong>
      {name.slice(index + needle.length)}
    </>
  );
}

type SearchHit = {
  key: string;
  harnessId: string;
  markId?: string | undefined;
  harnessName: string;
  option: ModelRow;
  name: string;
  selectable: boolean;
};

/**
 * The composer's Variant D (Minimal Notched Track) picker for harness, model,
 * effort, and inline usage: compact trigger pill (whose effort word yields
 * first to its bars at 719px or narrower, including 1280px laptop width,
 * before Permissions drops its label at 510px), top full-width search bar,
 * 44px left harness icon rail (unlocked only), fixed 216px single-line model
 * pane, hairline notched effort slider, and transparent 30px `% left` footer.
 * Cmd/Ctrl+Shift+M opens it.
 */

// Short windows need the space on both sides of the composer trigger.
const compactHarnessAnchor = {
  current: {
    getBoundingClientRect: () => new DOMRect(window.innerWidth / 2, 0, 0, 0),
  },
};

export function HarnessPicker({
  harnesses,
  harnessId,
  locked,
  onHarness,
  models,
  model,
  efforts,
  effort,
  onModel,
  onEffort,
  changeable,
  effortChangeable = changeable,
  reason,
  empty,
  loading = false,
  pending = false,
  note,
  notice,
  onOpenChange,
  openFromComposer,
  inputRef,
  held = false,
  shortcutActive = true,
  catalogsByHarness,
  onSelectHarnessModel,
  stale = false,
  catalogVersion,
  onRefresh,
  refreshing = false,
  usageSummary,
  onViewUsage,
  switching,
}: {
  /** Whether Cmd/Ctrl+Shift+M may open this picker. */
  shortcutActive?: boolean | undefined;
  /**
   * A model or effort change waits for the turn to end: a small clock in the
   * trigger, with what applies next in its tooltip (CH-19).
   */
  held?: boolean;
  harnesses: PickerHarness[];
  harnessId: string;
  /** A Chat keeps its harness; New Chat may switch. */
  locked: boolean;
  onHarness?: (id: string) => void;
  /** `runs_as` names what an alias row runs, for the trigger. */
  models: ModelRow[];
  /** The model in effect or picked; `null` is the one the harness marks default. */
  model: string | null;
  efforts: SettingOption[];
  /** `null` is the model's default effort, else the harness's own setting. */
  effort: string | null;
  onModel: (id: string) => void;
  onEffort: (id: string | null) => void;
  changeable: boolean;
  effortChangeable?: boolean | undefined;
  /** Why model and effort cannot be changed, when they cannot. */
  reason?: string | null | undefined;
  /** Why New Chat offers only the harness's default model. */
  empty?: string | null | undefined;
  /** The harness is being asked for its models: skeleton rows hold the space. */
  loading?: boolean;
  /** A change was sent and not yet answered: the spinner. */
  pending?: boolean;
  note?: string | null | undefined;
  /** What to do about a harness that is not ready, shown when it is chosen. */
  notice?:
    | ((id: string, selectHarness: (id: string) => void) => ReactNode)
    | undefined;
  onOpenChange?: ((open: boolean) => void) | undefined;
  openFromComposer?: PickerOpeners["model"] | undefined;
  /** Where focus returns after the popover closes: the message box. */
  inputRef: RefObject<HTMLTextAreaElement | null>;
  /** Cached catalogs for cross-harness search without triggering extra probes. */
  catalogsByHarness?: ReadonlyMap<string, HarnessOptions | null> | undefined;
  /** Switches harness and model together when picking a cross-harness search hit. */
  onSelectHarnessModel?:
    ((harnessId: string, modelId: string) => void) | undefined;
  /** Cold-paint snapshot is displayed while live confirmation runs. */
  stale?: boolean | undefined;
  /** Version label shown alongside cold-paint confirmation copy. */
  catalogVersion?: string | null | undefined;
  /** Re-checks models and readiness from the search bar refresh button. */
  onRefresh?: (() => void) | undefined;
  refreshing?: boolean | undefined;
  /** Inline `% left`, warning, or limit summary for the footer and trigger. */
  usageSummary?: PickerUsageSummary | null | undefined;
  /** Opens the UsageDialog from the footer `Usage ›` link. */
  onViewUsage?: (() => void) | undefined;
  /** An open Chat's way to another Harness, whose models start a switch. */
  switching?:
    | {
        /** Why that Harness cannot take this Chat, if it cannot. */
        blocked: (harnessId: string) => string | undefined;
        /** The Chat's own Harness, while somebody else is picked: going back is no switch. */
        stays?: string | undefined;
        onPick: (harnessId: string, modelId: string) => void;
      }
    | undefined;
}) {
  const [open, setOpen] = useState(false);
  const [all, setAll] = useState(false);
  const [query, setQuery] = useState("");
  const usageDescId = useId();
  const panelId = useId();
  const closingForUsageRef = useRef(false);
  const tabId = (id: string) => `${panelId}-tab-${id}`;
  const compact = useCompactChatPicker("harness");
  const waitingModels = useWaitingDelay(Boolean(loading), harnessId);
  const { homeAgent, discussion } = useAgentChat();
  const side = locked || homeAgent ? "top" : "bottom";
  const rail = !locked || Boolean(switching);
  // New Chat hides its own copy of a harness's notice while the popover shows it.
  useEffect(() => onOpenChange?.(open), [open, onOpenChange]);
  const [viewed, setViewed] = useState(harnessId);
  const changeOpen = useCallback(
    (next: boolean) => {
      setOpen(next);
      if (next) {
        setViewed(harnessId);
        setAll(false);
        setQuery("");
      }
    },
    [harnessId],
  );
  useImperativeHandle(openFromComposer, () => () => changeOpen(true), [
    changeOpen,
  ]);
  const tabList = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  // The current model is in view when the list opens (CH-18).
  const body = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open || compact || query.trim() !== "") return;
    const frame = requestAnimationFrame(() =>
      body.current
        ?.querySelector<HTMLElement>('.chat-picker-model[data-state="checked"]')
        ?.scrollIntoView?.({ block: "nearest" }),
    );
    return () => cancelAnimationFrame(frame);
  }, [compact, open, query, viewed]);
  const openPicker = useCallback(() => changeOpen(true), [changeOpen]);
  useHarnessPickerShortcut({
    active: shortcutActive,
    inputRef,
    triggerRef,
    onOpen: openPicker,
  });
  const harness = harnesses.find((item) => item.id === harnessId);
  const shown =
    models.find(
      (option) => option.id === model && (locked || option.allowed),
    ) ??
    models.find((option) => option.is_default && option.allowed) ??
    models.find((option) => option.allowed);
  const defaultEffort = efforts.find(
    (option) => option.is_default && option.allowed,
  );
  const effortId = effort ?? defaultEffort?.id ?? null;
  const bars = effortBars(efforts, effortId);
  // The trigger names a model only when the harness says which one runs: an
  // alias row by the model it runs, a chosen row by its name. "Default" names
  // nothing, so it is left out; the popover says it (LOOK-10).
  const modelLabel = shown ? modelNameOf(shown) : "";
  const effortLabel = efforts.find((option) => option.id === effortId)?.label;
  const availability =
    !locked && harness && !harness.ready && !(stale && modelLabel)
      ? harness.word
      : null;
  const showTriggerUsage =
    !availability &&
    Boolean(usageSummary) &&
    (usageSummary?.tone === "warning" || usageSummary?.tone === "limit");
  const name = [
    harness?.name,
    availability,
    modelLabel && `model ${modelLabel}`,
    effortLabel && `effort ${effortLabel}`,
  ]
    .filter(Boolean)
    .join(", ");
  const heldWords = [modelLabel, effortLabel].filter(Boolean).join(" · ");
  // A Chat keeps its harness: no rail when locked and unable to switch (STATIC-14).
  const tabs = rail
    ? harnesses
    : harnesses.filter((item) => item.id === harnessId);
  const tab = tabs.find((item) => item.id === viewed) ?? harness;
  const choose = (id: string) => {
    setViewed(id);
    if (!locked) onHarness?.(id);
  };
  const noticeContent =
    tab && !tab.ready && notice
      ? notice(tab.id, (id) => {
          choose(id);
          setOpen(false);
        })
      : null;
  const showingNotice = Boolean(noticeContent);
  const searchDisabled = showingNotice || loading;
  const trimmedQuery = query.trim();
  const searching = trimmedQuery !== "";
  // Another Harness's models, seen from an open Chat: none of them is chosen yet.
  const other = switching && viewed !== harnessId ? viewed : null;
  const otherCatalog = useHarnessOptions(other ?? undefined, undefined, {
    enabled: open,
  });
  const otherBlocked = other ? switching?.blocked(other) : undefined;
  const listed = other ? (otherCatalog?.options?.models ?? []) : models;
  const listLoading = other
    ? !otherCatalog?.options && !otherCatalog?.error
    : loading;
  const { rows, more, total } = shortList(
    listed,
    other ? null : (shown?.id ?? null),
    all,
  );

  const shownId = shown?.id ?? null;
  const searchHits: SearchHit[] = [];
  if (searching) {
    const needle = trimmedQuery.toLowerCase();
    const candidates = locked
      ? harnesses.filter((item) => item.id === harnessId)
      : harnesses;
    for (const item of candidates) {
      if (!locked && !item.ready && item.id !== harnessId) continue;
      const rawModels: ModelRow[] =
        item.id === harnessId
          ? models
          : (catalogsByHarness?.get(item.id)?.models ?? []);
      const deduped = dedupeAliased(
        rawModels,
        item.id === harnessId ? shownId : null,
      );
      const harnessMatches = item.name.toLowerCase().includes(needle);
      for (const option of deduped) {
        const row = rowOf(option);
        const matches =
          harnessMatches ||
          row.name.toLowerCase().includes(needle) ||
          option.label.toLowerCase().includes(needle) ||
          option.id.toLowerCase().includes(needle) ||
          Boolean(option.runs_as?.toLowerCase().includes(needle));
        if (!matches) continue;
        searchHits.push({
          key: `${item.id}\0${option.id}`,
          harnessId: item.id,
          markId: item.markId,
          harnessName: item.name,
          option,
          name: row.name,
          selectable:
            option.allowed && (item.id !== harnessId || changeable || !locked),
        });
      }
    }
  }

  const searchHitMap = new Map(searchHits.map((hit) => [hit.key, hit]));
  const matchingHarnessIds = new Set(searchHits.map((hit) => hit.harnessId));

  const allowedEfforts = efforts.filter(
    (option) => option.allowed || (locked && option.id === effortId),
  );
  const effortStops: EffortStop[] =
    allowedEfforts.length === 0
      ? []
      : [
          ...(defaultEffort ? [] : [{ value: OWN, label: "Default" }]),
          ...allowedEfforts.map((option) => ({
            value: option.id,
            label: option.label,
          })),
        ];

  const selectSearchHit = (hit: SearchHit) => {
    if (!hit.selectable) return;
    setViewed(hit.harnessId);
    if (hit.harnessId === harnessId) {
      onModel(hit.option.id);
      return;
    }
    if (onSelectHarnessModel) {
      onSelectHarnessModel(hit.harnessId, hit.option.id);
    } else {
      choose(hit.harnessId);
      onModel(hit.option.id);
    }
  };
  const clearSearch = () => {
    setQuery("");
    searchRef.current?.focus();
  };
  const onTabKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const index = tabs.findIndex((item) => item.id === tab?.id);
    const next =
      event.key === "ArrowDown"
        ? (index + 1) % tabs.length
        : event.key === "ArrowUp"
          ? (index - 1 + tabs.length) % tabs.length
          : event.key === "Home"
            ? 0
            : event.key === "End"
              ? tabs.length - 1
              : -1;
    const target = tabs[next];
    if (!target) return;
    event.preventDefault();
    choose(target.id);
    tabList.current
      ?.querySelector<HTMLButtonElement>(`[data-harness="${target.id}"]`)
      ?.focus();
  };
  const onSearchKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "ArrowDown") {
      const firstRow = body.current?.querySelector<HTMLElement>(
        ".chat-picker-model:not(:disabled)",
      );
      if (firstRow) {
        event.preventDefault();
        firstRow.focus();
      }
      return;
    }
    if (event.key === "Enter" && searching) {
      const firstHit = searchHits.find((hit) => hit.selectable);
      if (firstHit) {
        event.preventDefault();
        selectSearchHit(firstHit);
      }
    }
  };

  const footerNote = other
    ? (otherBlocked ??
      (other === switching?.stays
        ? null
        : `Switches to ${tab?.name ?? "it"} with your next message.`))
    : (reason ?? note ?? null);
  const formattedVersion = catalogVersion
    ? `v${catalogVersion.replace(/^v/, "")}`
    : null;
  const footerLeftTone: "healthy" | "warning" | "limit" =
    loading || showingNotice || stale
      ? "healthy"
      : (usageSummary?.tone ?? "healthy");
  const showFooterUsageDot =
    !loading &&
    !showingNotice &&
    !stale &&
    (usageSummary?.tone === "warning" || usageSummary?.tone === "limit");
  const noticeFooterText =
    tab?.status === "not_signed_in"
      ? "Local sign-in required"
      : (tab?.word ?? "Unavailable");
  const footerText = loading
    ? (empty ?? `Asking ${harness?.name ?? "it"} for its models…`)
    : showingNotice
      ? noticeFooterText
      : stale
        ? "Confirming models… cached snapshot ready"
        : footerNote
          ? showFooterUsageDot && usageSummary
            ? `${footerNote} · ${usageSummary.stripText}`
            : footerNote
          : (usageSummary?.stripText ?? null);
  const showUsageLink = Boolean(
    onViewUsage && !showingNotice && !loading && !stale,
  );
  const showFooter = Boolean(
    footerText || showUsageLink || (stale && formattedVersion),
  );

  return (
    <Popover open={open} onOpenChange={changeOpen}>
      {open && (
        <PopoverAnchor
          virtualRef={
            compact
              ? compactHarnessAnchor
              : {
                  current: {
                    getBoundingClientRect: () => {
                      const button =
                        triggerRef.current?.getBoundingClientRect();
                      const box =
                        inputRef.current?.form?.getBoundingClientRect();
                      if (!button || !box) return button ?? new DOMRect();
                      return new DOMRect(
                        button.left,
                        box.top,
                        button.width,
                        box.height,
                      );
                    },
                  },
                }
          }
        />
      )}
      <Tooltip
        shortcut={shortcutLabel("chat-model")}
        content={
          held ? `${heldWords || harness?.name} from your next message` : name
        }
      >
        <PopoverTrigger asChild>
          <Button
            ref={triggerRef}
            type="button"
            variant="ghost"
            size="compact-caption"
            data-control="model"
            data-harness-unavailable={availability ? "" : undefined}
            aria-label={held ? `${name}, from your next message` : name}
            aria-describedby={
              showTriggerUsage && usageSummary ? usageDescId : undefined
            }
            aria-keyshortcuts="Meta+Shift+M Control+Shift+M"
          >
            <HarnessMark
              harness={harnessId}
              markId={harness?.markId}
              name={harness?.name ?? harnessId}
              dim={harness ? !harness.ready : false}
              decorative
            />
            {availability ? (
              <span className="chat-control-label">
                <span className="chat-control-harness-name">
                  {harness?.name}
                </span>{" "}
                · {availability}
              </span>
            ) : modelLabel ? (
              <span className="chat-control-label">{modelLabel}</span>
            ) : loading ? (
              waitingModels ? (
                <span
                  className="chat-skeleton chat-control-skeleton"
                  aria-hidden
                />
              ) : (
                <span
                  className="block shrink-0 chat-control-skeleton"
                  aria-hidden
                />
              )
            ) : (
              <span className="chat-control-label" data-harness-name="">
                {harness?.name ?? harnessId}
              </span>
            )}
            {/* The bars stand in for the word only when the composer is narrow. */}
            {bars && <EffortGlyph {...bars} />}
            {effortLabel && (
              <span className="chat-control-effort">{effortLabel}</span>
            )}
            {showTriggerUsage && usageSummary && (
              <>
                {usageSummary.tone === "limit" ? (
                  <span
                    className="chat-control-usage-dot"
                    data-tone="limit"
                    aria-hidden="true"
                  />
                ) : (
                  <StatusDot tone="attention" size={6} />
                )}
                {usageSummary.triggerBadge && (
                  <span
                    className="chat-control-usage"
                    data-tone={usageSummary.tone}
                  >
                    {usageSummary.triggerBadge}
                  </span>
                )}
                <span id={usageDescId} className="sr-only">
                  {usageSummary.srText}
                </span>
              </>
            )}
            {held && !pending && (
              <Clock size={12} className="chat-control-held" aria-hidden />
            )}
            {pending ? (
              <Spinner size={12} aria-hidden />
            ) : (
              <ChevronDown aria-hidden />
            )}
          </Button>
        </PopoverTrigger>
      </Tooltip>
      <PopoverContent
        align={compact ? "center" : "start"}
        side={compact ? "bottom" : side}
        sideOffset={compact ? 8 : 6}
        {...((compact || (homeAgent && !locked)) && {
          collisionBoundary: [],
          collisionPadding: 8,
        })}
        variant="form-footer"
        className={rail ? "w-95" : "w-80"}
        data-agent-picker={homeAgent || discussion ? "" : undefined}
        data-chat-harness-picker={rail ? "" : undefined}
        data-compact-harness-picker={compact ? "" : undefined}
        aria-label="Harness and model"
        onOpenAutoFocus={(event) => {
          if (!searchDisabled && searchRef.current) {
            event.preventDefault();
            searchRef.current.focus();
          }
        }}
        onCloseAutoFocus={(event) => {
          if (closingForUsageRef.current) {
            closingForUsageRef.current = false;
            return;
          }
          event.preventDefault();
          inputRef.current?.focus();
        }}
      >
        <div className="chat-picker" data-switch={rail ? "" : undefined}>
          <div className="chat-picker-search">
            <Search
              size={14}
              className="chat-picker-search-icon"
              aria-hidden="true"
            />
            <input
              ref={searchRef}
              type="text"
              className="chat-picker-search-input"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={onSearchKeyDown}
              placeholder={
                locked ? "Search models…" : "Search all harnesses and models…"
              }
              aria-label="Search models"
              disabled={searchDisabled}
            />
            {searching && !searchDisabled ? (
              <Tooltip content="Clear search">
                <button
                  type="button"
                  className="chat-picker-search-btn"
                  aria-label="Clear search"
                  onClick={clearSearch}
                >
                  <X size={12} aria-hidden="true" />
                </button>
              </Tooltip>
            ) : onRefresh || stale || refreshing ? (
              <Tooltip content="Refresh models">
                <button
                  type="button"
                  className="chat-picker-search-btn"
                  aria-label="Refresh models"
                  disabled={refreshing || !onRefresh}
                  onClick={() => onRefresh?.()}
                >
                  {stale || refreshing ? (
                    <Spinner size={12} aria-hidden />
                  ) : (
                    <RefreshCw size={12} aria-hidden="true" />
                  )}
                </button>
              </Tooltip>
            ) : null}
          </div>

          <div className="chat-picker-split">
            {rail && (
              <div
                ref={tabList}
                className="chat-picker-rail"
                role="tablist"
                aria-label="Harness"
                aria-orientation="vertical"
                onKeyDown={onTabKey}
              >
                {tabs.map((item) => {
                  const selected = item.id === tab?.id;
                  const dimmed =
                    !item.ready ||
                    (searching && !matchingHarnessIds.has(item.id));
                  const hasSearchMatch =
                    searching &&
                    item.ready &&
                    matchingHarnessIds.has(item.id) &&
                    !selected;
                  return (
                    <Tooltip
                      key={item.id}
                      content={
                        item.ready
                          ? item.name
                          : `${item.name}${item.word ? ` · ${item.word}` : ""}`
                      }
                    >
                      <button
                        type="button"
                        role="tab"
                        id={tabId(item.id)}
                        aria-controls={panelId}
                        className="chat-picker-rail-tab"
                        data-harness={item.id}
                        aria-selected={selected}
                        tabIndex={selected ? 0 : -1}
                        data-dim={dimmed ? "" : undefined}
                        onMouseDown={(event) => event.preventDefault()}
                        onClick={() => choose(item.id)}
                      >
                        <HarnessMark
                          harness={item.id}
                          markId={item.markId}
                          name={item.name}
                          dim={!item.ready}
                          decorative
                        />
                        <span className="sr-only">
                          {item.name}
                          {!item.ready && item.word ? ` (${item.word})` : ""}
                        </span>
                        {!item.ready ? (
                          <span
                            className="chat-picker-rail-dot"
                            aria-hidden="true"
                          >
                            <StatusDot tone="attention" size={6} />
                          </span>
                        ) : hasSearchMatch ? (
                          <span
                            className="chat-picker-rail-match-dot"
                            aria-hidden="true"
                          />
                        ) : null}
                      </button>
                    </Tooltip>
                  );
                })}
              </div>
            )}

            <div
              ref={body}
              className="chat-picker-body"
              {...(rail && {
                role: "tabpanel",
                id: panelId,
                "aria-labelledby": tab ? tabId(tab.id) : undefined,
              })}
            >
              {noticeContent ? (
                noticeContent
              ) : listLoading ? (
                <div
                  className="chat-picker-skeleton-pane"
                  role="status"
                  aria-label={empty ?? "Asking for its models…"}
                >
                  {[0, 1, 2].map((index) => (
                    <span
                      key={index}
                      className="chat-skeleton chat-picker-skeleton-model"
                      aria-hidden
                    />
                  ))}
                </div>
              ) : searching ? (
                searchHits.length === 0 ? (
                  <div className="chat-picker-empty">
                    <p className="chat-picker-empty-title">No matches</p>
                    <p className="chat-picker-empty-note">
                      No models match “{trimmedQuery}”.
                    </p>
                    <Button
                      type="button"
                      variant="outline"
                      size="xs"
                      onClick={clearSearch}
                    >
                      Clear search
                    </Button>
                  </div>
                ) : (
                  <RadioGroup.Root
                    className="chat-picker-models"
                    aria-label="Search results"
                    value={shown ? `${harnessId}\0${shown.id}` : ""}
                    onValueChange={(key) => {
                      const hit = searchHitMap.get(key);
                      if (hit) selectSearchHit(hit);
                    }}
                    disabled={!changeable && locked}
                  >
                    {searchHits.map((hit) => {
                      const checked =
                        hit.harnessId === harnessId &&
                        hit.option.id === shown?.id;
                      return (
                        <RadioGroup.Item
                          key={hit.key}
                          value={hit.key}
                          disabled={!hit.selectable}
                          className="chat-picker-model"
                        >
                          {!locked && (
                            <HarnessMark
                              harness={hit.harnessId}
                              markId={hit.markId}
                              name={hit.harnessName}
                              decorative
                            />
                          )}
                          <span className="chat-picker-model-name">
                            {highlightMatch(hit.name, trimmedQuery)}
                          </span>
                          {!locked && (
                            <span className="chat-picker-model-meta">
                              {hit.harnessName}
                            </span>
                          )}
                          <span
                            className="chat-picker-model-check"
                            data-push={locked ? "" : undefined}
                          >
                            {checked ? (
                              <Check size={14} aria-hidden="true" />
                            ) : null}
                          </span>
                        </RadioGroup.Item>
                      );
                    })}
                  </RadioGroup.Root>
                )
              ) : (
                <div className="chat-picker-models">
                  <RadioGroup.Root
                    className="chat-picker-model-list"
                    aria-label="Models"
                    value={other ? "" : (shown?.id ?? OWN)}
                    onValueChange={(id) => {
                      if (!other) return onModel(id);
                      switching?.onPick(other, id);
                      setOpen(false);
                    }}
                    disabled={other ? Boolean(otherBlocked) : !changeable}
                  >
                    {listed.length === 0 ? (
                      <RadioGroup.Item
                        value={OWN}
                        className="chat-picker-model"
                      >
                        <span className="chat-picker-model-name">Default</span>
                        <span className="chat-picker-model-check" data-push="">
                          <Check size={14} aria-hidden="true" />
                        </span>
                      </RadioGroup.Item>
                    ) : (
                      rows.map((option) => {
                        const row = rowOf(option);
                        return (
                          <RadioGroup.Item
                            key={option.id}
                            value={option.id}
                            disabled={!option.allowed}
                            className="chat-picker-model"
                          >
                            <span className="chat-picker-model-name">
                              {row.name}
                            </span>
                            {row.tagged && (
                              <span className="chat-picker-model-meta">
                                Default
                              </span>
                            )}
                            <span
                              className="chat-picker-model-check"
                              data-push={row.tagged ? undefined : ""}
                            >
                              {!other && option.id === shown?.id ? (
                                <Check size={14} aria-hidden="true" />
                              ) : null}
                            </span>
                          </RadioGroup.Item>
                        );
                      })
                    )}
                  </RadioGroup.Root>
                  {listed.length === 0 && (
                    <p className="chat-picker-empty-note">
                      {empty ?? `${harness?.name ?? "It"} chooses its model.`}
                    </p>
                  )}
                  {(more > 0 || (all && total > SHORT_LIST)) && (
                    <button
                      type="button"
                      className="chat-picker-more"
                      aria-expanded={all}
                      onClick={() => setAll((prev) => !prev)}
                    >
                      <span>
                        {all ? "Fewer models" : `More models (${more})`}
                      </span>
                      <ChevronRight
                        size={14}
                        className="chat-picker-more-chev"
                        aria-hidden="true"
                      />
                    </button>
                  )}
                </div>
              )}
            </div>
          </div>
          {!showingNotice && !other && (
            <EffortSlider
              stops={effortStops}
              value={effortId ?? OWN}
              onValueChange={(next) => onEffort(next === OWN ? null : next)}
              disabled={!effortChangeable}
              loading={loading}
            />
          )}

          {showFooter && (
            <div className="chat-picker-footer">
              <span
                className="chat-picker-footer-text"
                data-tone={
                  footerLeftTone === "healthy" ? undefined : footerLeftTone
                }
              >
                {showFooterUsageDot &&
                  (usageSummary?.tone === "limit" ? (
                    <span
                      className="chat-picker-footer-dot"
                      data-tone="limit"
                      aria-hidden="true"
                    />
                  ) : (
                    <StatusDot tone="attention" size={6} />
                  ))}
                <span>{footerText}</span>
              </span>
              {stale && formattedVersion ? (
                <span className="chat-picker-footer-version">
                  {formattedVersion}
                </span>
              ) : showUsageLink ? (
                <button
                  type="button"
                  className="chat-picker-usage-link"
                  onClick={() => {
                    closingForUsageRef.current = true;
                    changeOpen(false);
                    onViewUsage?.();
                  }}
                >
                  <span>Usage</span>
                  <ChevronRight size={12} aria-hidden="true" />
                </button>
              ) : null}
            </div>
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}

/** A trigger that cannot open, with why in its tooltip. */
function ReadOnly({
  reason,
  children,
}: {
  reason: string;
  children: ReactNode;
}) {
  return (
    <Tooltip content={reason}>
      <Button
        type="button"
        variant="ghost"
        size="compact-caption"
        data-control="permission"
        readOnly
        aria-disabled="true"
      >
        {children}
      </Button>
    </Tooltip>
  );
}

type Option = HarnessSetting["options"][number];

function OptionLine({ option }: { option: Option }) {
  return (
    <span className="chat-pick-option">
      <span className="chat-pick-option-line">
        <span>{option.label}</span>
        {option.is_default && <small>Default</small>}
      </span>
      {option.description && (
        <small className="chat-pick-option-note">{option.description}</small>
      )}
    </span>
  );
}

/**
 * The small Permissions trigger beside the picker. It always names the mode
 * that applies ("Ask before edits"), never a bare "Default" (STATIC-13). Full
 * access, where the harness never asks, trades the shield for a struck one, so
 * it reads at a glance, and picking it asks first. The composer swaps the
 * label for the shield when its other controls need the space.
 */
function PermissionPicker({
  setting,
  value,
  harness,
  onChange,
  openFromComposer,
  inputRef,
  before = false,
  held = false,
  discussion = false,
  to,
}: {
  /** A discussion's box draws the checked shield. */
  discussion?: boolean;
  /** The Agent the choice is for; the harness when there is none. */
  to?: string | undefined;
  /** The change waits for the turn to end: a clock and a tooltip (CH-19). */
  held?: boolean;
  setting: HarnessSetting;
  value: string | null;
  harness: string;
  onChange: (value: string) => void;
  openFromComposer?: PickerOpeners["permission"] | undefined;
  inputRef: RefObject<HTMLTextAreaElement | null>;
  /** New Chat: no session yet, so no option is the session's own. */
  before?: boolean;
}) {
  const [open, setOpen] = useState(false);
  // Full access waits for a yes in its own step, once the menu has closed.
  const [confirming, setConfirming] = useState<string | null>(null);
  const next = useRef<{ confirm: string } | "menu" | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const { homeAgent } = useAgentChat();
  const side = before && !homeAgent ? "bottom" : "top";
  const [gap, setGap] = useState(6);
  const show = useCallback(
    (shows: boolean) => {
      if (shows) setGap(composerMenuOffset(trigger.current, side));
      setOpen(shows);
    },
    [side],
  );
  useImperativeHandle(openFromComposer, () => () => show(true), [show]);
  const shown = value ?? shownOf(setting);
  const label = shown ? labelOf(setting, shown) : "Permissions";
  const givesFullAccess = (id: string | null) =>
    setting.options.find((option) => option.id === id)?.permission ===
    "full_access";
  const fullAccess = givesFullAccess(shown);
  const Mark = fullAccess ? ShieldOff : Shield;
  const face = (
    <>
      <span data-permission-mark="" aria-hidden>
        {(discussion || homeAgent) && !fullAccess ? (
          <DesktopIcon name="ShieldCheck" />
        ) : (
          <Mark />
        )}
      </span>
      <span className="chat-control-label chat-permission-label">{label}</span>
    </>
  );
  if (!setting.changeable)
    return (
      <ReadOnly reason={setting.reason ?? `Set in ${harness}'s settings`}>
        <span className="sr-only">Permissions: {label}</span>
        <span aria-hidden="true" className="contents">
          {face}
        </span>
      </ReadOnly>
    );
  const answer = (then: "menu" | null) => {
    next.current = then;
    setConfirming(null);
  };
  const menu = (
    <DropdownMenu open={open} onOpenChange={show}>
      <Tooltip content={held ? `${label} applies on the next turn` : null}>
        <DropdownMenuTrigger asChild>
          <Button
            ref={trigger}
            type="button"
            variant="ghost"
            size="compact-caption"
            data-control="permission"
            aria-label={
              held
                ? `Permissions: ${label}, applies on the next turn`
                : `Permissions: ${label}`
            }
          >
            {face}
            {held && !changePending(setting) && (
              <Clock size={12} className="chat-control-held" aria-hidden />
            )}
            {changePending(setting) ? (
              <Spinner size={12} aria-hidden />
            ) : (
              <ChevronDown aria-hidden />
            )}
          </Button>
        </DropdownMenuTrigger>
      </Tooltip>
      <DropdownMenuContent
        align="start"
        side={side}
        sideOffset={gap}
        collisionBoundary={[]}
        collisionPadding={8}
        data-menu-inset="tight"
        data-chat-permission-menu=""
        className="w-80 min-w-0 max-w-(--radix-dropdown-menu-content-available-width) max-h-(--radix-dropdown-menu-content-available-height)!"
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          const then = next.current;
          next.current = null;
          if (then && then !== "menu") setConfirming(then.confirm);
          else inputRef.current?.focus();
        }}
      >
        <DropdownMenuLabel>Permissions</DropdownMenuLabel>
        <DropdownMenuRadioGroup
          value={shown ?? ""}
          onValueChange={(id) => {
            if (givesFullAccess(id) && !fullAccess)
              next.current = { confirm: id };
            else onChange(id);
          }}
        >
          {setting.options
            .filter((option) => option.allowed || option.id === shown)
            .map((option) => (
              <DropdownMenuRadioItem
                key={option.id}
                value={option.id}
                disabled={!option.allowed}
                className="items-start wrap-anywhere whitespace-normal"
                data-chat-permission-option={
                  homeAgent || discussion ? "" : undefined
                }
              >
                {option.permission === "full_access" ? (
                  <ShieldOff aria-hidden="true" className="text-icon-caution" />
                ) : (
                  <Shield aria-hidden="true" />
                )}
                <OptionLine
                  option={before ? { ...option, is_default: false } : option}
                />
              </DropdownMenuRadioItem>
            ))}
        </DropdownMenuRadioGroup>
        <DropdownMenuSeparator />
        {/* The whole explanation is visible: a menu note cannot take focus. */}
        <p className="chat-pick-note">
          {homeAgent
            ? `This Chat only. ${homeAgent.name}’s settings are unchanged.`
            : `This Chat only. Your ${harness} settings are unchanged.`}
        </p>
      </DropdownMenuContent>
    </DropdownMenu>
  );
  const confirm = (
    <Popover
      open={confirming !== null}
      onOpenChange={(shows) => !shows && answer(null)}
    >
      <PopoverAnchor virtualRef={trigger as RefObject<HTMLButtonElement>} />
      <FullAccessConfirm
        to={to ?? homeAgent?.name ?? harness}
        harness={harness}
        before={before}
        remember={before && !homeAgent}
        side={side}
        sideOffset={gap}
        onBack={() => answer("menu")}
        onClose={() => answer(null)}
        onAllow={() => {
          if (confirming) onChange(confirming);
          answer(null);
        }}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          const then = next.current;
          next.current = null;
          if (then === "menu") show(true);
          else inputRef.current?.focus();
        }}
      />
    </Popover>
  );
  return (
    <>
      {menu}
      {confirm}
    </>
  );
}

/**
 * A Chat's control row: the picker on its harness, whose models and efforts
 * are what the live session reported, and Permissions. Before the session
 * reports, a Chat started here shows what New Chat started it with, so the
 * triggers do not change as the session starts (LIVE-6). A choice applies from
 * the next message; while it is pending the chevron is a spinner and the value
 * shown is the one in effect.
 */
type ComposerControlsProps = {
  /** The one Agent this Chat is with; none when several share it. */
  agentName?: string | undefined;
  chat: ChatState;
  onChange: (setting: Setting, value: string) => void;
  inputRef: RefObject<HTMLTextAreaElement | null>;
  openers: PickerOpeners;
  shortcutActive?: boolean | undefined;
};

/** The order New Chat lists the Harnesses in. */
const RAIL = ["claude-code", "codex", "antigravity"];
const inRailOrder = <T extends { id: string }>(harnesses: T[]) =>
  harnesses.sort((a, b) => RAIL.indexOf(a.id) - RAIL.indexOf(b.id));

/**
 * The other Harnesses this Chat can switch to. An Automation's Chat keeps the one it
 * was set up with, so it has none.
 */
function useSwitching(chat: ChatState) {
  const choices = useHandoverChoices(
    chat.id,
    true,
    `${chat.harness.id} ${chat.handover?.id ?? ""}`,
  );
  const { choose } = useHandoverPick(chat.id);
  const from = choices?.from;
  const others = (choices?.harnesses ?? []).filter(
    (one) => one.blocker?.code !== "automation",
  );
  if (!from || others.length === 0) return undefined;
  const find = (harnessId: string) =>
    others.find((one) => one.to.harness.id === harnessId);
  return {
    from,
    harnesses: others.map((one) => one.to.harness),
    blocked: (harnessId: string) => find(harnessId)?.blocker?.sentence,
    onPick: (harnessId: string, modelId: string) => {
      const other = find(harnessId);
      if (other) choose(other.to, from, { model: modelId });
    },
  };
}

function ComposerControlsBody({
  chat,
  onChange,
  inputRef,
  openers,
  shortcutActive = true,
  agentName,
  markId,
}: ComposerControlsProps & { markId?: string | undefined }) {
  const { discussion = false, homeAgent } = useAgentChat();
  const model = chat.settings?.model;
  const effort = chat.settings?.effort;
  const reported = chat.settings?.permission;
  const start = model || effort ? undefined : startOf(chat.id);
  const permission =
    reported ??
    (start?.pick.permission && start.options.permission
      ? {
          ...start.options.permission,
          current: start.pick.permission,
          changeable: false,
          reason: `From ${chat.harness.name}'s first message`,
        }
      : null);
  const tabs = [
    {
      id: chat.harness.id,
      ...(markId && { markId }),
      name: chat.harness.name,
      ready: true,
    },
  ];
  const changeable = Boolean(model?.changeable || effort?.changeable);
  const permissionId = permission ? shownOf(permission) : null;
  const starting = `${chat.harness.name} lists its models once the Chat's session starts.`;
  const switching = useSwitching(chat);
  return (
    <div className="chat-controls" role="group" aria-label="Harness settings">
      <HarnessPicker
        harnesses={inRailOrder([
          ...tabs,
          ...(switching?.harnesses.map((one) => ({ ...one, ready: true })) ??
            []),
        ])}
        harnessId={chat.harness.id}
        locked
        {...(switching && { switching })}
        shortcutActive={shortcutActive}
        models={model?.options ?? start?.options.models ?? []}
        model={model ? shownOf(model) : (start?.pick.model ?? null)}
        efforts={
          effort?.options ?? (start ? effortsOf(start.options, start.pick) : [])
        }
        effort={effort ? shownOf(effort) : (start?.pick.effort ?? null)}
        onModel={(id) => onChange("model", id)}
        onEffort={(id) => id && onChange("effort", id)}
        changeable={Boolean(model?.changeable)}
        effortChangeable={Boolean(effort?.changeable)}
        reason={
          model || effort
            ? changeable
              ? null
              : (model?.reason ??
                effort?.reason ??
                `Set in ${chat.harness.name}'s settings`)
            : starting
        }
        empty={
          model ? null : `${chat.harness.name} hasn't reported its model yet.`
        }
        pending={changePending(model) || changePending(effort)}
        note={
          homeAgent
            ? `This Chat only. ${homeAgent.name}’s settings are unchanged.`
            : NEXT_MESSAGE
        }
        held={changeHeld(model) || changeHeld(effort)}
        inputRef={inputRef}
        openFromComposer={openers.model}
      />
      {permission && (permissionId || homeAgent || discussion) && (
        <PermissionPicker
          discussion={discussion}
          to={agentName}
          setting={permission}
          held={changeHeld(permission)}
          value={permissionId}
          harness={chat.harness.name}
          onChange={(value) => onChange("permission", value)}
          inputRef={inputRef}
          openFromComposer={openers.permission}
        />
      )}
    </div>
  );
}

function ComposerControlsWithFallbackMark(props: ComposerControlsProps) {
  // mark_id is harness-level rather than account-specific.
  const storeTarget = useHarnessTarget(props.chat.harness.id);
  return (
    <ComposerControlsBody {...props} markId={storeTarget?.status?.mark_id} />
  );
}

// Why the controls of a sent message only show what was chosen.
const SENT = "Chosen for the message that is waiting. Edit it to change.";

/** The controls while the next message is for somebody else: theirs, not the Chat's. */
function DestinationControls({
  chat,
  to,
  pick,
  inputRef,
  openers,
  shortcutActive = true,
  onChange,
}: ComposerControlsProps & {
  to: HandoverParty;
  /** Absent once the message is sent: nothing can be changed then. */
  pick: HandoverPick | null;
}) {
  const { homeAgent } = useAgentChat();
  const { clear, settle } = useHandoverPick(chat.id);
  const others = useSwitching(chat);
  const choice = pick?.choice;
  const options =
    useHarnessOptions(to.harness.id, choice?.account_id)?.options ?? undefined;
  const chosen = {
    model: choice?.model ?? to.model ?? null,
    effort: choice?.effort ?? to.effort ?? null,
    permission: choice?.permission ?? to.permission?.id ?? null,
  };
  // The same one going on with another Harness: the others stay one press away.
  const switching = pick &&
    others && {
      ...others,
      stays: chat.harness.id,
      harnesses: [
        chat.harness,
        ...others.harnesses.filter((one) => one.id !== chat.harness.id),
      ],
      onPick: (harnessId: string, modelId: string) => {
        if (harnessId !== chat.harness.id)
          return others.onPick(harnessId, modelId);
        clear();
        if (modelId !== chat.settings?.model?.current)
          onChange("model", modelId);
      },
    };
  const switches =
    switching && to.agent?.id === switching.from.agent?.id
      ? switching
      : undefined;
  // Until the Harness has answered, its own word for the permission holds the place.
  const permission: HarnessSetting | undefined = options?.permission
    ? {
        ...options.permission,
        ...(!pick && { changeable: false, reason: SENT }),
      }
    : to.permission && {
        current: to.permission.id,
        options: [{ ...to.permission, is_default: false, allowed: true }],
        changeable: false,
        applies_from: "next_turn",
      };
  return (
    <div className="chat-controls" role="group" aria-label="Harness settings">
      <HarnessPicker
        harnesses={inRailOrder(
          [
            to.harness,
            ...(switches?.harnesses.filter((one) => one.id !== to.harness.id) ??
              []),
          ].map((one) => ({ ...one, ready: true })),
        )}
        harnessId={to.harness.id}
        locked
        {...(switches && { switching: switches })}
        shortcutActive={shortcutActive}
        models={options?.models ?? []}
        model={modelOf(options, chosen)?.id ?? null}
        efforts={effortsOf(options, chosen)}
        effort={chosen.effort}
        onModel={(id) => {
          const next = withModel(options, chosen, id);
          // An unset effort is dropped from what is sent.
          settle({
            model: id,
            effort: next.effort ?? undefined,
          } as HandoverSettings);
        }}
        onEffort={(id) =>
          settle({ effort: id ?? undefined } as HandoverSettings)
        }
        changeable={Boolean(pick && options?.models.length)}
        loading={!options}
        reason={pick ? null : SENT}
        empty={
          options
            ? `${options.unavailable?.replace(/\.$/, "") ?? `${to.harness.name} listed no models`}. It will use its default model.`
            : `Asking ${to.harness.name} for its models…`
        }
        note={
          homeAgent
            ? `This Chat only. ${homeAgent.name}’s settings are unchanged.`
            : null
        }
        inputRef={inputRef}
        openFromComposer={openers.model}
      />
      {permission && (
        <PermissionPicker
          setting={permission}
          value={chosen.permission}
          harness={to.harness.name}
          before={Boolean(switches)}
          onChange={(value) => settle({ permission: value })}
          inputRef={inputRef}
          openFromComposer={openers.permission}
        />
      )}
    </div>
  );
}

export function ComposerControls(props: ComposerControlsProps) {
  const { pick } = useHandoverPick(props.chat.id);
  const to = props.chat.handover?.to ?? pick?.to;
  if (to)
    return (
      <DestinationControls
        {...props}
        to={to}
        pick={props.chat.handover ? null : pick}
      />
    );
  if (props.chat.harness.mark_id) {
    return (
      <ComposerControlsBody {...props} markId={props.chat.harness.mark_id} />
    );
  }
  return <ComposerControlsWithFallbackMark {...props} />;
}

/**
 * The picker's place while the harnesses are checked: holds its slot silently
 * inside 300 ms, then shows "Checking harnesses…" beside the 12px spinner. It
 * is disabled, so it shows no chevron, and its tooltip says why (CH-14).
 */
function CheckingHarnesses() {
  const slow = useWaitingDelay(true);
  return (
    <div className="chat-controls" role="group" aria-label="Harness settings">
      <Tooltip content="Checking which harnesses are installed">
        <Button
          type="button"
          variant="ghost"
          size="compact-caption"
          data-control="model"
          aria-disabled="true"
          aria-label="Checking which harnesses are installed…"
        >
          {slow ? (
            <>
              <Spinner size={12} aria-hidden />
              <span className="chat-control-label">Checking harnesses…</span>
            </>
          ) : (
            <>
              <span className="block shrink-0 chat-control-mark" aria-hidden />
              <span
                className="block shrink-0 chat-control-skeleton"
                aria-hidden
              />
            </>
          )}
        </Button>
      </Tooltip>
    </div>
  );
}

/**
 * New Chat's control row, before any session: the picker over every harness,
 * with the models, efforts and permission modes each one reported to the host.
 * A harness that reported none offers only its Default and says so. Before the
 * harnesses are known (`harnessId` null) the row holds its place with a
 * disabled picker, so nothing moves when they arrive (LIVE-11).
 */
export function NewChatControls({
  harnesses,
  harnessId,
  onHarness,
  options,
  pick,
  onPick,
  notice,
  onOpenChange,
  inputRef,
  openers,
  shortcutActive = true,
  catalogsByHarness,
  onSelectHarnessModel,
  stale = false,
  catalogVersion,
  onRefresh,
  refreshing = false,
  usageSummary,
  onViewUsage,
}: {
  harnesses: HarnessStatus[];
  harnessId: string | null;
  onHarness: (id: string) => void;
  /** What the chosen harness reported; `undefined` while it is being asked. */
  options: HarnessOptions | undefined;
  pick: Pick;
  onPick: (pick: Pick) => void;
  notice: (id: string, selectHarness: (id: string) => void) => ReactNode;
  onOpenChange?: (open: boolean) => void;
  inputRef: RefObject<HTMLTextAreaElement | null>;
  openers: PickerOpeners;
  shortcutActive?: boolean | undefined;
  catalogsByHarness?: ReadonlyMap<string, HarnessOptions | null> | undefined;
  onSelectHarnessModel?:
    ((harnessId: string, modelId: string) => void) | undefined;
  stale?: boolean | undefined;
  catalogVersion?: string | null | undefined;
  onRefresh?: (() => void) | undefined;
  refreshing?: boolean | undefined;
  usageSummary?: PickerUsageSummary | null | undefined;
  onViewUsage?: (() => void) | undefined;
}) {
  const { homeAgent } = useAgentChat();
  if (!harnessId) return <CheckingHarnesses />;
  const harness = harnesses.find((item) => item.id === harnessId);
  const name = harness?.name ?? harnessId;
  const permission = options?.permission;
  const loading = !options && Boolean(harness?.usable);
  return (
    <div className="chat-controls" role="group" aria-label="Harness settings">
      <HarnessPicker
        harnesses={harnesses.map(pickerHarness)}
        harnessId={harnessId}
        locked={false}
        shortcutActive={shortcutActive}
        onHarness={onHarness}
        models={options?.models ?? []}
        model={modelOf(options, pick)?.id ?? null}
        efforts={effortsOf(options, pick)}
        effort={pick.effort}
        onModel={(id) => onPick(withModel(options, pick, id))}
        onEffort={(id) => onPick({ ...pick, effort: id })}
        changeable={Boolean(options?.models.length)}
        loading={loading}
        empty={
          options
            ? `${options.unavailable?.replace(/\.$/, "") ?? `${name} listed no models`}. It will use its default model.`
            : `Asking ${name} for its models…`
        }
        notice={notice}
        note={
          homeAgent
            ? `This Chat only. ${homeAgent.name}’s settings are unchanged.`
            : null
        }
        onOpenChange={onOpenChange}
        inputRef={inputRef}
        openFromComposer={openers.model}
        catalogsByHarness={catalogsByHarness}
        onSelectHarnessModel={onSelectHarnessModel}
        stale={stale}
        catalogVersion={catalogVersion}
        onRefresh={onRefresh}
        refreshing={refreshing}
        usageSummary={usageSummary}
        onViewUsage={onViewUsage}
      />
      {permission && (permission.changeable || homeAgent) && (
        <PermissionPicker
          setting={permission}
          value={pick.permission}
          harness={name}
          before
          onChange={(value) => onPick({ ...pick, permission: value })}
          inputRef={inputRef}
          openFromComposer={openers.permission}
        />
      )}
    </div>
  );
}
