import {
  useContext,
  useEffect,
  useEffectEvent,
  useLayoutEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
} from "react";
import { ArchiveRestore } from "@/lib/icons";
import { shortcutLabel } from "@/lib/shortcuts";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Count } from "@/components/ui/count";
import { FailureAlert } from "@/components/ui/failure-alert";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { Input } from "@/components/ui/input";
import {
  PaneHeader,
  PaneHeaderButton,
  ReturnCrumb,
} from "@/components/ui/list-header";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
} from "@/components/ui/popover";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { Tooltip } from "@/components/ui/tooltip";
import { useChatRequests } from "@/features/chats/use-chats";
import { ContextGraphNavigation } from "@/features/documents/navigation";
import { MainObjectHeaderControls } from "@/features/tabs/MainObjectWorkspace";
import { noun } from "@/lib/format";
import { PLAN_NAME_MAX_LENGTH } from "@/lib/limits";
import { plansClient, type Plan } from "@/lib/api/plans";
import { lazyView } from "@/app/lazy-view";
import { useRead } from "@/lib/workspace-reads";
import { PlanActionRows } from "./PlanActionRows";
import { PlanDocumentPicker } from "./PlanDocuments";
import { PlanRing } from "./PlanProgress";
import {
  usePlanAction,
  usePlanArchive,
  type PlanViewState,
} from "./usePlanView";
import type { PlanHeaderState } from "./usePlanHeaderState";
import { planReviewRead } from "./review/reads";
import "./plan.css";

export type PlanMode = "overview" | "list" | "board" | "dependencies";

const LazyAddTicketsDialog = lazyView(() =>
  import("./AddTicketsDialog").then((module) => module.AddTicketsDialog),
);

const LazyPlanReviewDialog = lazyView(() =>
  import("./review/PlanReviewDialog").then((module) => module.PlanReviewDialog),
);

const CONDENSE_VIEW_BELOW = 520;
/** A main object's header keeps one row with its actions, so it folds earlier. */
const CONDENSE_MAIN_OBJECT_BELOW = 764;

const PLAN_VIEWS: { value: PlanMode; label: string }[] = [
  { value: "overview", label: "Overview" },
  { value: "list", label: "List" },
  { value: "board", label: "Board" },
  { value: "dependencies", label: "Flow" },
];

/** The controls shared by all four Plan views. */
export function PlanHeader({
  plan,
  plans,
  state,
  mode,
  onModeChange,
  onShowTicketView,
  controls,
  compact = false,
  narrow = false,
  edit,
  backTo,
  onBack,
  detailsOpen = false,
  detailsDocked = false,
  detailsId,
  detailsToggleRef,
  detailsAttention = false,
  onToggleDetails,
  tabsOpen = false,
  tabsRunningTerminal = false,
  onToggleTabs,
}: {
  plan: Plan;
  plans: Plan[];
  state: PlanViewState;
  mode: PlanMode;
  onModeChange: (mode: PlanMode) => void;
  onShowTicketView: () => void;
  /** Filter and Display controls, reached through More. */
  controls?: ReactNode;
  /**
   * The header of one pane beside an open ticket: the views fold into a menu
   * ("List ⌄") and the labelled buttons into icons, so it fits a 48px row in
   * a 400px pane. The caller places it as that pane's first row; without it
   * the header spans the whole panel (DESIGN.md section 10).
   */
  compact?: boolean;
  /** Narrow stacked layout: collapse labelled secondary buttons so the view switcher fits without truncating. */
  narrow?: boolean;
  /** The header's transient state, held by the workspace so it outlives a move. */
  edit: PlanHeaderState;
  /** The place a Plan promoted from another main object returns to, by name. */
  backTo?: string | undefined;
  onBack?: (() => void) | undefined;
  detailsOpen?: boolean | undefined;
  detailsDocked?: boolean | undefined;
  detailsId?: string | undefined;
  detailsToggleRef?: RefObject<HTMLButtonElement | null> | undefined;
  detailsAttention?: boolean | undefined;
  onToggleDetails?: (() => void) | undefined;
  tabsOpen?: boolean | undefined;
  tabsRunningTerminal?: boolean | undefined;
  onToggleTabs?: (() => void) | undefined;
}) {
  const { view, loadError, reload, pending, adding, setAdding } = state;
  const [addMounted, setAddMounted] = useState(adding);
  if (adding && !addMounted) setAddMounted(true);
  const { requestChat } = useChatRequests();
  const act = usePlanAction(state);
  const openGraph = useContext(ContextGraphNavigation);
  const {
    renaming,
    setRenaming,
    name,
    setName,
    nameError,
    setNameError,
    linking,
    setLinking,
    optionsOpen,
    setOptionsOpen,
  } = edit;
  // The list's own copy is current after a change; the loaded view adds counts.
  const current = view?.plan.id === plan.id ? view.plan : plan;
  const {
    archive,
    pending: archivePending,
    dialog: archiveDialog,
  } = usePlanArchive(current, state);

  const header = useRef<HTMLDivElement>(null);
  const nameInput = useRef<HTMLInputElement>(null);
  const actionsButton = useRef<HTMLButtonElement>(null);
  const [narrowHeader, setNarrowHeader] = useState(false);
  const hosting = Boolean(onToggleDetails && onToggleTabs);
  useLayoutEffect(() => {
    const element = header.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => {
      const width = entry?.contentRect.width ?? 0;
      if (width > 0)
        setNarrowHeader(
          width < (hosting ? CONDENSE_MAIN_OBJECT_BELOW : CONDENSE_VIEW_BELOW),
        );
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [hosting]);
  // What a menu item opened, so the menu does not take focus back from it.
  const afterMenu = useRef<"rename" | "link" | "options" | "review" | null>(
    null,
  );
  const [choosingReview, setChoosingReview] = useState(false);
  const review = useRead(planReviewRead, plan.id).value;
  // Nothing to choose, nothing to offer.
  const reviewable = Boolean(review && (review.can_choose || review.once));
  function startRename() {
    setName(current.name);
    setNameError("");
    setRenaming(true);
  }
  const renameAvailable = !current.archived && !pending && !renaming;
  // F2 renames the Plan from its header, or when nothing has focus. In the list
  // or detail panes focus is on a ticket, so F2 there is not about the Plan.
  useEffect(() => {
    if (!renameAvailable) return;
    const onKey = (event: globalThis.KeyboardEvent) => {
      if (event.key !== "F2") return;
      const target = event.target as HTMLElement | null;
      const inHeader = Boolean(target && header.current?.contains(target));
      if (!inHeader && target !== document.body) return;
      if (target?.closest("input, textarea, [contenteditable='true']")) return;
      event.preventDefault();
      setName(current.name);
      setNameError("");
      setRenaming(true);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [renameAvailable, current.name, setName, setNameError, setRenaming]);
  // A rename that carried over to a moved header keeps what was typed.
  const focusName = useEffectEvent(() => {
    nameInput.current?.focus();
    if (name === current.name) nameInput.current?.select();
  });
  useEffect(() => {
    if (renaming) focusName();
  }, [renaming]);
  function endRename() {
    setRenaming(false);
    setNameError("");
    window.setTimeout(() =>
      document.getElementById("tickets-heading")?.focus(),
    );
  }
  async function rename() {
    if (!name.trim()) {
      setNameError("A Plan needs a name.");
      return;
    }
    if (name.trim() === current.name) return endRename();
    if (
      await act(
        () => plansClient.change(plan.id, name, null),
        `rename ${current.name}`,
      )
    )
      endRename();
  }
  function renameKey(event: KeyboardEvent) {
    if (event.key === "Enter") {
      event.preventDefault();
      void rename();
    } else if (event.key === "Escape") {
      event.stopPropagation();
      endRename();
    }
  }
  const reactivate = () =>
    void act(
      () => plansClient.change(plan.id, null, false),
      `reactivate ${current.name}`,
    );

  function startChat() {
    const specId = view?.plan.spec_document_id;
    const spec = view?.documents.find(
      (document) => document.id === specId && !document.trashed,
    );
    requestChat({
      kind: "new",
      start: {
        intent: "discuss",
        plan: { kind: "plan", id: plan.id, title: current.name },
        spec: spec
          ? { kind: "document", id: spec.id, title: spec.heading }
          : null,
        folder: null,
      },
    });
  }

  // Counts include parents and subtickets; a Duplicate is resolved by its
  // original and a Canceled ticket will not be done, so neither holds
  // progress back.
  const total = view
    ? Object.values(view.counts).reduce((sum, n) => sum + n, 0)
    : null;
  // A Plan that hosts Details and Tabs keeps one 48px row once it is narrow:
  // the view switch and Start chat fold into a menu and an icon, as they do
  // beside a list.
  const singleRowCondensed = compact || (hosting && narrowHeader);
  const condensed = singleRowCondensed || narrowHeader;
  const viewSwitch = condensed ? (
    // The same trigger as the Chats list's scope menu ("Chats ⌄").
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost"
          size="compact"
          data-plan-view=""
          title="Plan view"
        >
          <span className="truncate">
            {PLAN_VIEWS.find((item) => item.value === mode)?.label}
          </span>
          <DesktopIcon name="ChevronDown" size="inherit" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuRadioGroup
          value={mode}
          onValueChange={(next) => onModeChange(next as PlanMode)}
        >
          {PLAN_VIEWS.map((item) => (
            <DropdownMenuRadioItem key={item.value} value={item.value}>
              {item.label}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  ) : (
    <SegmentedControl
      aria-label="Plan view"
      value={mode}
      onValueChange={onModeChange}
      options={PLAN_VIEWS}
    />
  );
  return (
    <div
      className="plan-header"
      data-condensed={condensed || undefined}
      data-main-object={hosting || undefined}
      ref={header}
    >
      <PaneHeader
        variant={singleRowCondensed ? "default" : "responsive"}
        title={current.name}
        titleId="tickets-heading"
        {...(onBack && {
          leading: (
            <ReturnCrumb
              origin="Back"
              label={`Back to ${backTo ?? "the previous page"}`}
              separator={false}
              iconOnly
              onReturn={onBack}
            />
          ),
        })}
        titleLevel={mode === "overview" ? null : 1}
        icon={
          hosting ? (
            // Design v4: the Plan's own icon leads a main object's header.
            <DesktopIcon name="Layers" />
          ) : view ? (
            <PlanRing name={current.name} counts={view.counts} decorative />
          ) : (
            <span className="plan-ring-slot" />
          )
        }
        titleEditor={
          renaming ? (
            // The field takes the title's place at its height and weight.
            <span className="plan-name-field">
              <Input
                ref={nameInput}
                variant="inline"
                className="h-8"
                aria-label="Plan name"
                maxLength={PLAN_NAME_MAX_LENGTH}
                aria-invalid={nameError ? true : undefined}
                aria-describedby="plan-context-note"
                value={name}
                onChange={(event) => {
                  setName(event.target.value);
                  setNameError("");
                }}
                onKeyDown={renameKey}
              />
            </span>
          ) : undefined
        }
        count={
          total !== null &&
          total > 0 && (
            <Count>
              {total}
              <span className="sr-only"> {noun(total, "ticket")}</span>
            </Count>
          )
        }
        actions={
          <>
            {condensed && viewSwitch}
            {view && !loadError && !current.archived && condensed && (
              <IconButton
                size="icon-compact"
                label="Start chat with this plan"
                onClick={startChat}
              >
                <DesktopIcon name="MessageCircle" size={16} />
              </IconButton>
            )}
            {view && !loadError && !current.archived && !condensed && (
              <span className="plan-start-chat">
                <Tooltip content="Start chat with this plan" side="bottom">
                  <Button
                    aria-label="Start chat with this plan"
                    variant="outline"
                    size="compact"
                    className="w-full"
                    onClick={startChat}
                  >
                    <DesktopIcon name="MessageCircle" size={14} />
                    <span>Start chat</span>
                  </Button>
                </Tooltip>
              </span>
            )}
            {!condensed && viewSwitch}
            {current.archived ? (
              <PaneHeaderButton
                variant={condensed ? "ghost" : "outline"}
                icon={<ArchiveRestore />}
                label="Reactivate"
                iconOnly={condensed || narrow}
                disabled={pending}
                onClick={reactivate}
              />
            ) : mode === "overview" && !compact ? null : (
              // The Overview has Add tickets beside its Plan | Tickets switch.
              <PaneHeaderButton
                variant={condensed ? "ghost" : "outline"}
                icon={
                  <DesktopIcon
                    name="Plus"
                    size={condensed || narrow ? 16 : 14}
                  />
                }
                label="Add tickets"
                iconOnly={condensed || narrow}
                disabled={pending}
                onClick={() => setAdding(true)}
              />
            )}
            {/* An archived Plan has one action left: a direct button, not a
                one-item menu (plans PL-11). */}
            {current.archived ? (
              openGraph && (
                <IconButton
                  label="Open graph"
                  onClick={() => openGraph(plan.id)}
                >
                  <DesktopIcon name="Network" />
                </IconButton>
              )
            ) : (
              <Popover open={optionsOpen} onOpenChange={setOptionsOpen}>
                <DropdownMenu>
                  <PopoverAnchor asChild>
                    <DropdownMenuTrigger asChild>
                      <IconButton ref={actionsButton} label="Plan actions">
                        <DesktopIcon name="Ellipsis" />
                      </IconButton>
                    </DropdownMenuTrigger>
                  </PopoverAnchor>
                  <DropdownMenuContent
                    align="end"
                    style={{ minWidth: 208 }}
                    onCloseAutoFocus={(event) => {
                      // The next surface takes focus after the menu releases it.
                      if (!afterMenu.current) return;
                      event.preventDefault();
                      if (afterMenu.current === "rename") {
                        nameInput.current?.focus();
                        nameInput.current?.select();
                      }
                      afterMenu.current = null;
                    }}
                  >
                    <PlanActionRows
                      actions={{
                        ...(!plan.archived && { todayId: plan.id }),
                        ...(openGraph && {
                          onOpenGraph: () => openGraph(plan.id),
                        }),
                        extra: (reviewable || controls) && (
                          <>
                            {reviewable && (
                              <DropdownMenuItem
                                onSelect={() => {
                                  afterMenu.current = "review";
                                  setChoosingReview(true);
                                }}
                              >
                                <DesktopIcon name="Check" size={14} />
                                How you review…
                              </DropdownMenuItem>
                            )}
                            {controls && (
                              <DropdownMenuItem
                                onSelect={() => {
                                  afterMenu.current = "options";
                                  onShowTicketView();
                                  setOptionsOpen(true);
                                }}
                              >
                                <DesktopIcon
                                  name="SlidersHorizontal"
                                  size={14}
                                />
                                Filter and display…
                              </DropdownMenuItem>
                            )}
                          </>
                        ),
                        rename: {
                          disabled: pending,
                          inline: { shortcut: shortcutLabel("plan-rename") },
                          run: () => {
                            afterMenu.current = "rename";
                            startRename();
                          },
                        },
                        linkDocument: {
                          disabled: pending || !view,
                          run: () => {
                            afterMenu.current = "link";
                            setLinking(true);
                          },
                        },
                        ...(view &&
                          !loadError && {
                            startChat: { run: startChat },
                          }),
                        archive: {
                          archived: false,
                          disabled: pending || archivePending,
                          run: archive,
                        },
                      }}
                    />
                  </DropdownMenuContent>
                </DropdownMenu>
                <PopoverContent
                  align="end"
                  aria-label="Plan list options"
                  onCloseAutoFocus={(event) => {
                    event.preventDefault();
                    actionsButton.current?.focus();
                  }}
                >
                  <div className="plan-list-options">{controls}</div>
                </PopoverContent>
              </Popover>
            )}
            {!compact && onToggleDetails && onToggleTabs && (
              <MainObjectHeaderControls
                detailsLabel="Plan details"
                detailsOpen={detailsOpen}
                detailsDocked={detailsDocked}
                detailsId={detailsId}
                detailsToggleRef={detailsToggleRef}
                detailsAttention={detailsAttention}
                onToggleDetails={onToggleDetails}
                tabsOpen={tabsOpen}
                tabsRunningTerminal={tabsRunningTerminal}
                onToggleTabs={onToggleTabs}
              />
            )}
          </>
        }
      >
        {current.archived && <Badge size="sm">Archived</Badge>}
      </PaneHeader>
      {mode !== "overview" && loadError && (
        <FailureAlert failure={loadError} onRetry={reload} size="compact" />
      )}
      {renaming && (
        <span
          id="plan-context-note"
          className="plan-context-note"
          data-invalid={nameError ? "" : undefined}
          role={nameError ? "alert" : undefined}
        >
          {nameError || "Enter saves · Esc cancels"}
        </span>
      )}
      {choosingReview && (
        <LazyPlanReviewDialog
          planId={plan.id}
          open={choosingReview}
          onOpenChange={setChoosingReview}
        />
      )}
      {view && (
        <PlanDocumentPicker
          view={view}
          state={state}
          linking={linking}
          onLinkingChange={setLinking}
          anchor={actionsButton}
        />
      )}
      {addMounted && (
        <LazyAddTicketsDialog
          plan={current}
          plans={plans}
          open={adding}
          onOpenChange={setAdding}
          state={state}
        />
      )}
      {archiveDialog}
    </div>
  );
}
