import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Suspense,
  lazy,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { Button } from "@/components/ui/button";
import { CopyButton } from "@/components/ui/copy-button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { IconButton } from "@/components/ui/icon-button";
import { OverlayBoundary } from "@/components/ui/overlay-boundary";
import { StatusLineRegion } from "@/components/ui/status-line";
import { useCopy } from "@/components/ui/use-copy";
import { useStatusLine } from "@/components/ui/use-status-line";
const ArtifactTabStage = lazy(() =>
  import("@/features/artifacts/chat/ArtifactTabStage").then((module) => ({
    default: module.ArtifactTabStage,
  })),
);
import { PlanNavigation } from "@/features/documents/navigation";
import { PlanOverview } from "@/features/plans/PlanOverview";
import { overviewWork as projectOverviewWork } from "@/features/plans/plan-overview-work";
import { usePlanView } from "@/features/plans/usePlanView";
import type { ArtifactTabRequest } from "@/features/artifacts/chat/artifact-open";
import type { MentionTarget } from "@/features/tickets/Backlinks";
import { TicketNavigation } from "@/features/tickets/navigation";
import { OpenTicket, useOpenTicket } from "@/features/tickets/open-ticket";
import { TicketPage } from "@/features/tickets/TicketPage";
import type { Project } from "@/lib/api/client";
import type { Plan } from "@/lib/api/plans";
import { ticketExportMarkdown } from "@/lib/api/portable-export";
import type { MainObjectRecordKind } from "./owner-tabs";
import { RecordTabContext } from "./record-tab-context";
import type {
  RecordClickOptions,
  RecordTabTarget,
} from "./record-tab-navigation";
import "./record-tab.css";

const noopReportPlanActivity = () => {};

export type RecordTabStageProps = {
  recordKind: MainObjectRecordKind;
  id: string;
  reference?: string | undefined;
  title?: string | undefined;
  active: boolean;
  preview?: boolean | undefined;
  projects: Project[];
  plans: Plan[];
  onKeepPreview: () => void;
  onOpenRecordTab?:
    | ((
        target: RecordTabTarget,
        options?: { keep?: boolean | undefined },
      ) => void)
    | undefined;
  onPromoteRecord?: ((target: RecordTabTarget) => void) | undefined;
  onUpdateTitle?: ((title: string) => void) | undefined;
  onCloseTab?: (() => void) | undefined;
  /** The Artifact version an Artifact tab shows. */
  version?: string | undefined;
  onVersion?: ((version: string | null) => void) | undefined;
  onOpenArtifact?: ((request: ArtifactTabRequest) => void) | undefined;
};

type TicketMutationFingerprint = {
  id: string;
  status: string;
  title: string;
  body: string;
  tags: string;
  latestActivityId: string;
  updatedAt: string;
};

function TicketMutationWatcher({
  active,
  preview,
  onKeepPreview,
}: {
  active: boolean;
  preview: boolean;
  onKeepPreview: () => void;
}) {
  const { record: ticket } = useOpenTicket();
  const baseline = useRef<TicketMutationFingerprint | null>(null);

  useEffect(() => {
    const next: TicketMutationFingerprint = {
      id: ticket.id,
      status: ticket.status,
      title: ticket.title,
      body: ticket.body,
      tags: ticket.tags.join("\0"),
      latestActivityId: ticket.latest_update?.activity_id ?? "",
      updatedAt: ticket.updated_at ?? "",
    };
    const previous = baseline.current;
    baseline.current = next;
    if (!previous || previous.id !== next.id) return;
    const mutated =
      previous.status !== next.status ||
      previous.title !== next.title ||
      previous.body !== next.body ||
      previous.tags !== next.tags ||
      previous.latestActivityId !== next.latestActivityId ||
      previous.updatedAt !== next.updatedAt;
    if (mutated && active && preview) {
      onKeepPreview();
    }
  }, [
    ticket.id,
    ticket.status,
    ticket.title,
    ticket.body,
    ticket.tags,
    ticket.latest_update?.activity_id,
    ticket.updated_at,
    active,
    preview,
    onKeepPreview,
  ]);

  return null;
}

function TicketRecordStage({
  reference,
  active,
  preview,
  projects,
  plans,
  onKeepPreview,
  onOpenRecordTab,
  onPromoteRecord,
  onCloseTab,
}: {
  reference: string;
  active: boolean;
  preview: boolean;
  projects: Project[];
  plans: Plan[];
  onKeepPreview: () => void;
  onOpenRecordTab?:
    | ((
        target: RecordTabTarget,
        options?: { keep?: boolean | undefined },
      ) => void)
    | undefined;
  onPromoteRecord?: ((target: RecordTabTarget) => void) | undefined;
  onCloseTab?: (() => void) | undefined;
}) {
  const [boundary, setBoundary] = useState<HTMLDivElement | null>(null);
  const { copy } = useCopy();
  const statusLine = useStatusLine();

  const handleTicketSelect = useCallback(
    (nextRef: string | null, options?: RecordClickOptions) => {
      if (!nextRef) return;
      const target: RecordTabTarget = {
        recordKind: "ticket",
        reference: nextRef,
        ...(options?.title && { title: options.title }),
      };
      if (options?.promote) {
        onPromoteRecord?.(target);
        return;
      }
      if (onOpenRecordTab) {
        onOpenRecordTab(target, options?.keep ? { keep: true } : undefined);
      } else {
        onPromoteRecord?.(target);
      }
    },
    [onOpenRecordTab, onPromoteRecord],
  );

  const handlePlanSelect = useCallback(
    (planId: string, options?: RecordClickOptions) => {
      const knownPlan = plans.find((item) => item.id === planId);
      const target: RecordTabTarget = {
        recordKind: "plan",
        id: planId,
        ...(options?.title
          ? { title: options.title }
          : knownPlan?.name
            ? { title: knownPlan.name }
            : {}),
      };
      if (options?.promote) {
        onPromoteRecord?.(target);
        return;
      }
      if (onOpenRecordTab) {
        onOpenRecordTab(target, options?.keep ? { keep: true } : undefined);
      } else {
        onPromoteRecord?.(target);
      }
    },
    [onOpenRecordTab, onPromoteRecord, plans],
  );

  const handleMention = useCallback(
    (target: MentionTarget) => {
      handleTicketSelect(target.reference);
    },
    [handleTicketSelect],
  );

  const promoteSelf = useCallback(() => {
    onPromoteRecord?.({ recordKind: "ticket", reference });
  }, [onPromoteRecord, reference]);

  const copyText = useCallback(
    async (label: string, text: string | Promise<string>) => {
      const ok = await copy(label, text);
      statusLine.show(
        ok
          ? { message: `Copied ${label.toLowerCase()}` }
          : {
              tone: "error",
              message: `Couldn't copy the ${label.toLowerCase()}.`,
            },
      );
    },
    [copy, statusLine],
  );

  const markEdited = useCallback(() => {
    if (preview) onKeepPreview();
  }, [preview, onKeepPreview]);

  return (
    <div
      ref={setBoundary}
      className="record-tab-stage"
      data-record-tab="ticket"
      data-record-reference={reference}
    >
      <div className="ui-reader-bar reader-bar" data-reader-bar="ticket">
        <span className="reader-bar-ref">{reference}</span>
        <CopyButton
          label="Copy reference"
          text={reference}
          size="icon-compact"
        />
        <span className="reader-bar-spacer" aria-hidden="true" />
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <IconButton label={`Actions for ${reference}`} size="icon-compact">
              <DesktopIcon name="Ellipsis" size="inherit" />
            </IconButton>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuGroup>
              <DropdownMenuItem
                onSelect={() => void copyText("Reference", reference)}
              >
                <DesktopIcon name="Copy" size="inherit" />
                Copy reference
              </DropdownMenuItem>
              <DropdownMenuItem
                onSelect={() =>
                  void copyText("Markdown", ticketExportMarkdown(reference))
                }
              >
                <DesktopIcon name="FileText" size={15} />
                Copy as Markdown
              </DropdownMenuItem>
            </DropdownMenuGroup>
            {onPromoteRecord && (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuGroup>
                  <DropdownMenuItem onSelect={promoteSelf}>
                    <DesktopIcon name="ArrowUpRight" size="inherit" />
                    Open in main view
                  </DropdownMenuItem>
                </DropdownMenuGroup>
              </>
            )}
            {onCloseTab && (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuGroup>
                  <DropdownMenuItem onSelect={onCloseTab}>
                    <DesktopIcon name="X" size="inherit" />
                    Close tab
                  </DropdownMenuItem>
                </DropdownMenuGroup>
              </>
            )}
          </DropdownMenuContent>
        </DropdownMenu>
        <Button
          type="button"
          variant="outline"
          size="compact"
          className="shrink-0"
          aria-label={`Open ${reference} as main view`}
          disabled={!onPromoteRecord}
          onClick={promoteSelf}
        >
          <span>Open</span>
          <DesktopIcon name="ArrowUpRight" size={14} />
        </Button>
      </div>
      <div
        className="record-tab-scroll record-tab-ticket-body"
        data-density="tab ticket"
        onInputCapture={markEdited}
        onChangeCapture={markEdited}
      >
        <OverlayBoundary element={boundary}>
          <TicketNavigation.Provider value={handleTicketSelect}>
            <PlanNavigation.Provider value={handlePlanSelect}>
              <OpenTicket reference={reference} hidden={!active}>
                <TicketMutationWatcher
                  active={active}
                  preview={preview}
                  onKeepPreview={onKeepPreview}
                />
                <TicketPage
                  active={active}
                  reading={active}
                  rail={false}
                  projects={projects}
                  plans={plans}
                  select={handleTicketSelect}
                  noteTarget={null}
                  mention={null}
                  onMention={handleMention}
                  tabPlan={handlePlanSelect}
                />
              </OpenTicket>
            </PlanNavigation.Provider>
          </TicketNavigation.Provider>
        </OverlayBoundary>
      </div>
    </div>
  );
}

type PlanMutationFingerprint = {
  id: string;
  name: string;
  purpose: string;
  archived: boolean;
  specId: string;
};

function PlanRecordStage({
  planId,
  title,
  active,
  preview,
  projects,
  plans,
  onKeepPreview,
  onOpenRecordTab,
  onPromoteRecord,
  onUpdateTitle,
  onCloseTab,
}: {
  planId: string;
  title?: string | undefined;
  active: boolean;
  preview: boolean;
  projects: Project[];
  plans: Plan[];
  onKeepPreview: () => void;
  onOpenRecordTab?:
    | ((
        target: RecordTabTarget,
        options?: { keep?: boolean | undefined },
      ) => void)
    | undefined;
  onPromoteRecord?: ((target: RecordTabTarget) => void) | undefined;
  onUpdateTitle?: ((title: string) => void) | undefined;
  onCloseTab?: (() => void) | undefined;
}) {
  const [boundary, setBoundary] = useState<HTMLDivElement | null>(null);
  const paneRef = useRef<HTMLElement | null>(null);
  const state = usePlanView(planId);
  const work = useMemo(
    () => (state.view ? projectOverviewWork(state.view) : null),
    [state.view],
  );
  const fallbackPlan = useMemo<Plan>(
    () =>
      plans.find((item) => item.id === planId) ?? {
        id: planId,
        name: title || "Plan",
        purpose: "",
        archived: false,
      },
    [plans, planId, title],
  );
  const resolvedPlan =
    state.view?.plan.id === planId ? state.view.plan : fallbackPlan;

  useEffect(() => {
    const loadedName = state.view?.plan.name;
    if (loadedName && loadedName !== title) {
      onUpdateTitle?.(loadedName);
    }
  }, [state.view?.plan.name, title, onUpdateTitle]);

  const baseline = useRef<PlanMutationFingerprint | null>(null);
  useEffect(() => {
    const loaded = state.view?.plan;
    if (!loaded || loaded.id !== planId) return;
    const next: PlanMutationFingerprint = {
      id: loaded.id,
      name: loaded.name,
      purpose: loaded.purpose,
      archived: loaded.archived,
      specId: loaded.spec_document_id ?? "",
    };
    const previous = baseline.current;
    baseline.current = next;
    if (!previous || previous.id !== next.id) return;
    const mutated =
      previous.name !== next.name ||
      previous.purpose !== next.purpose ||
      previous.archived !== next.archived ||
      previous.specId !== next.specId;
    if (mutated && active && preview) {
      onKeepPreview();
    }
  }, [state.view?.plan, planId, active, preview, onKeepPreview]);

  const { copy } = useCopy();
  const statusLine = useStatusLine();

  const handleTicketOpen = useCallback(
    (
      reference: string,
      _trigger?: HTMLElement,
      options?: RecordClickOptions,
    ) => {
      const target: RecordTabTarget = {
        recordKind: "ticket",
        reference,
        ...(options?.title && { title: options.title }),
      };
      if (options?.promote) {
        onPromoteRecord?.(target);
        return;
      }
      if (onOpenRecordTab) {
        onOpenRecordTab(target, options?.keep ? { keep: true } : undefined);
      } else {
        onPromoteRecord?.(target);
      }
    },
    [onOpenRecordTab, onPromoteRecord],
  );

  const handleTicketNavigate = useCallback(
    (reference: string, options?: RecordClickOptions) => {
      handleTicketOpen(reference, undefined, options);
    },
    [handleTicketOpen],
  );

  const handlePlanNavigate = useCallback(
    (nextPlanId: string, options?: RecordClickOptions) => {
      const known = plans.find((item) => item.id === nextPlanId);
      const target: RecordTabTarget = {
        recordKind: "plan",
        id: nextPlanId,
        ...(options?.title
          ? { title: options.title }
          : known?.name
            ? { title: known.name }
            : {}),
      };
      if (options?.promote) {
        onPromoteRecord?.(target);
        return;
      }
      if (onOpenRecordTab) {
        onOpenRecordTab(target, options?.keep ? { keep: true } : undefined);
      } else {
        onPromoteRecord?.(target);
      }
    },
    [onOpenRecordTab, onPromoteRecord, plans],
  );

  const promoteSelf = useCallback(() => {
    onPromoteRecord?.({
      recordKind: "plan",
      id: planId,
      title: resolvedPlan.name,
    });
  }, [onPromoteRecord, planId, resolvedPlan.name]);

  const copyPlanName = useCallback(async () => {
    const ok = await copy("Plan name", resolvedPlan.name);
    statusLine.show(
      ok
        ? { message: "Copied plan name" }
        : { tone: "error", message: "Couldn't copy the plan name." },
    );
  }, [copy, resolvedPlan.name, statusLine]);

  const markEdited = useCallback(() => {
    if (preview) onKeepPreview();
  }, [preview, onKeepPreview]);

  return (
    <div
      ref={setBoundary}
      className="record-tab-stage"
      data-record-tab="plan"
      data-record-plan-id={planId}
    >
      <div className="ui-reader-bar reader-bar" data-reader-bar="plan">
        <span className="contents">
          <span className="inline-flex reader-bar-icon">
            <DesktopIcon name="Layers" size={15} />
          </span>
        </span>
        <span className="ui-reader-bar-title reader-bar-title">Plan</span>
        <span className="reader-bar-spacer" aria-hidden="true" />
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <IconButton
              label={`Actions for ${resolvedPlan.name}`}
              size="icon-compact"
            >
              <DesktopIcon name="Ellipsis" size="inherit" />
            </IconButton>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end">
            <DropdownMenuGroup>
              <DropdownMenuItem onSelect={() => void copyPlanName()}>
                <DesktopIcon name="Copy" size="inherit" />
                Copy Plan name
              </DropdownMenuItem>
            </DropdownMenuGroup>
            {onPromoteRecord && (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuGroup>
                  <DropdownMenuItem onSelect={promoteSelf}>
                    <DesktopIcon name="ArrowUpRight" size="inherit" />
                    Open in main view
                  </DropdownMenuItem>
                </DropdownMenuGroup>
              </>
            )}
            {onCloseTab && (
              <>
                <DropdownMenuSeparator />
                <DropdownMenuGroup>
                  <DropdownMenuItem onSelect={onCloseTab}>
                    <DesktopIcon name="X" size="inherit" />
                    Close tab
                  </DropdownMenuItem>
                </DropdownMenuGroup>
              </>
            )}
          </DropdownMenuContent>
        </DropdownMenu>
        <Button
          type="button"
          variant="outline"
          size="compact"
          className="shrink-0"
          aria-label={`Open ${resolvedPlan.name} as main view`}
          disabled={!onPromoteRecord}
          onClick={promoteSelf}
        >
          <span>Open</span>
          <DesktopIcon name="ArrowUpRight" size={14} />
        </Button>
      </div>
      <div
        className="record-tab-scroll record-tab-plan-body"
        data-density="tab plan"
        onInputCapture={markEdited}
        onChangeCapture={markEdited}
      >
        <OverlayBoundary element={boundary}>
          <TicketNavigation.Provider value={handleTicketNavigate}>
            <PlanNavigation.Provider value={handlePlanNavigate}>
              <RecordTabContext value={true}>
                <PlanOverview
                  key={planId}
                  plan={resolvedPlan}
                  plans={plans}
                  state={state}
                  work={work}
                  projects={projects}
                  selected={null}
                  onOpen={handleTicketOpen}
                  paneRef={paneRef}
                  activityVisible={active}
                  onActivitySeen={noopReportPlanActivity}
                  narrow
                />
              </RecordTabContext>
            </PlanNavigation.Provider>
          </TicketNavigation.Provider>
        </OverlayBoundary>
      </div>
    </div>
  );
}

/**
 * Renders a Ticket or Plan record inside a narrow Tabs panel tab with the
 * Design v4 `40px` sticky `.reader-bar`, full editing/interaction, auto-keep on
 * mutation, and `Open ↗` promotion to the main object.
 */
export function RecordTabStage({
  recordKind,
  id,
  reference,
  title,
  active,
  preview = false,
  projects,
  plans,
  onKeepPreview,
  onOpenRecordTab,
  onPromoteRecord,
  onUpdateTitle,
  onCloseTab,
  version,
  onVersion,
  onOpenArtifact,
}: RecordTabStageProps) {
  return (
    <StatusLineRegion>
      {recordKind === "ticket" ? (
        <TicketRecordStage
          reference={reference ?? id}
          active={active}
          preview={preview}
          projects={projects}
          plans={plans}
          onKeepPreview={onKeepPreview}
          onOpenRecordTab={onOpenRecordTab}
          onPromoteRecord={onPromoteRecord}
          onCloseTab={onCloseTab}
        />
      ) : recordKind === "plan" ? (
        <PlanRecordStage
          planId={id}
          title={title}
          active={active}
          preview={preview}
          projects={projects}
          plans={plans}
          onKeepPreview={onKeepPreview}
          onOpenRecordTab={onOpenRecordTab}
          onPromoteRecord={onPromoteRecord}
          onUpdateTitle={onUpdateTitle}
          onCloseTab={onCloseTab}
        />
      ) : recordKind === "artifact" && onVersion ? (
        <Suspense fallback={null}>
          <ArtifactTabStage
            key={id}
            id={id}
            version={version}
            title={title}
            active={active}
            onVersion={onVersion}
            onUpdateTitle={onUpdateTitle}
            onOpenArtifact={onOpenArtifact}
          />
        </Suspense>
      ) : (
        <div
          className="main-tab-placeholder"
          role="region"
          aria-label={title ?? id}
        >
          <p>{title ?? id}</p>
        </div>
      )}
    </StatusLineRegion>
  );
}
