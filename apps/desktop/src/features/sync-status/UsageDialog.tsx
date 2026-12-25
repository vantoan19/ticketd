import { useId, useRef, useState, useSyncExternalStore, type RefObject } from "react";
import { ChevronRight, RefreshCw } from "lucide-react";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { DialogShell } from "@/components/ui/dialog-shell";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import type { CodexAccount, HarnessStatus } from "@/features/chats/client";
import {
  harnessTargetKey,
  namedAccountAgent,
  useHarnessStore,
  useTrackedCodexAccounts,
  type HarnessTargetSnapshot,
} from "@/features/chats/harness-store";
import { AgentUsageSummary, CodexAccountUsage } from "./AgentUsageSummary";
import type { useAgentUsage } from "./agent-usage";

type Usage = ReturnType<typeof useAgentUsage>;

type RefreshAnnouncement =
  | {
      now: number;
      results: {
        key: string;
        name: string | undefined;
        snapshot: HarnessTargetSnapshot;
      }[];
    }
  | "pending"
  | "failed"
  | null;

export function UsageButton({
  agent,
  usage,
  model,
}: {
  agent: HarnessStatus;
  usage: Usage;
  model?: string | null | undefined;
}) {
  const id = useId();
  const button = useRef<HTMLButtonElement>(null);
  const [view, setView] = useState<string | null>(null);
  return (
    <>
      <Button
        type="button"
        size="compact-wrap"
        variant="ghost"
        ref={button}
        aria-describedby={id}
        aria-label={`View usage for ${agent.name}`}
        onClick={() => setView("system")}
      >
        <span id={id} className="contents">
          <AgentUsageSummary
            agent={agent}
            now={usage.now}
            reading={usage.reading(agent)}
            model={model}
            meter="inline"
          />
        </span>
      </Button>
      {view && (
        <UsageDialog
          returnFocus={button}
          view={view}
          onView={setView}
          system={agent}
          usage={usage}
          model={model}
        />
      )}
    </>
  );
}

export function UsageDialog({
  system,
  accounts,
  usage,
  view,
  onView,
  model,
  returnFocus,
  resolveReturnFocus,
}: {
  system: HarnessStatus | undefined;
  accounts?: readonly CodexAccount[];
  usage: Usage;
  view: string;
  onView: (view: string | null) => void;
  model?: string | null | undefined;
  returnFocus?: RefObject<HTMLElement | null>;
  resolveReturnFocus?: () => HTMLElement | null;
}) {
  const store = useHarnessStore();
  const targets = useSyncExternalStore(store.subscribe, store.getTargets);
  const profiles = useTrackedCodexAccounts([]);
  const refreshRequest = useRef(0);
  const [state, setState] = useState<{
    view: string;
    busy: boolean;
    failure: FailureDescription | null;
    announcement: RefreshAnnouncement;
  }>({ view, busy: false, failure: null, announcement: null });
  const active =
    state.view === view
      ? state
      : { view, busy: false, failure: null, announcement: null };
  const systemHarnessId = system?.id ?? "codex";
  const liveSystemTarget = targets.get(harnessTargetKey(systemHarnessId));
  const systemAgent = liveSystemTarget
    ? (liveSystemTarget.status ?? undefined)
    : system;
  const rows = [
    {
      id: "system",
      harnessId: systemHarnessId,
      accountId: undefined as string | undefined,
      name: system?.id === "codex" || accounts ? "System login" : system?.name,
      agent: systemAgent,
    },
    ...(accounts ?? []).map(({ id, name }) => ({
      id,
      harnessId: systemHarnessId,
      accountId: id,
      name,
      agent: namedAccountAgent(id, profiles),
    })),
  ];
  const current = rows.find((row) => row.id === view);
  const liveUsage: Usage = {
    now: usage.now,
    reading: (agent) =>
      targets.get(harnessTargetKey(agent.id, agent.account_id))?.usage ??
      usage.reading(agent),
  };
  return (
    <DialogShell
      size="sm"
      open
      onOpenChange={(open) => {
        if (!open) {
          refreshRequest.current++;
          onView(null);
        }
      }}
      title={current ? `${current.name} usage` : "Codex usage"}
      primaryLabel={active.busy ? "Refreshing…" : "Force refresh"}
      primaryIcon={<RefreshCw aria-hidden />}
      blockedReason={null}
      busy={active.busy}
      onSubmit={() => {
        if (active.busy) return;
        const mine = ++refreshRequest.current;
        const refreshView = view;
        setState({
          view: refreshView,
          busy: true,
          failure: null,
          announcement: "pending",
        });
        const targetsToRefresh = current ? [current] : rows;
        void Promise.all(
          targetsToRefresh.map(async (row) => ({
            key: row.id,
            name: row.name,
            snapshot: await store.refreshTarget(row.harnessId, row.accountId, {
              force: true,
              withUsage: true,
            }),
          })),
        ).then(
          (results) => {
            if (refreshRequest.current !== mine) return;
            setState({
              view: refreshView,
              busy: false,
              failure: null,
              announcement: { now: Date.now(), results },
            });
          },
          (reason: unknown) => {
            if (refreshRequest.current !== mine) return;
            setState({
              view: refreshView,
              busy: false,
              failure: describeFailure(reason, "refresh usage"),
              announcement: "failed",
            });
          },
        );
      }}
      cancelLabel="Close"
      error={
        active.failure && (
          <FailureAlert failure={active.failure} size="compact" />
        )
      }
      {...(resolveReturnFocus && { resolveReturnFocus })}
      {...(returnFocus && { returnFocus })}
      footerLeading={
        current &&
        rows.length > 1 && (
          <Button
            type="button"
            variant="ghost"
            size="compact"
            onClick={() => {
              refreshRequest.current++;
              onView("all");
            }}
          >
            All accounts
          </Button>
        )
      }
    >
      <div role="status" className="sr-only">
        {(() => {
          const announcement = active.announcement;
          if (!announcement || announcement === "pending") return null;
          if (announcement === "failed") return "Usage refresh failed.";
          return (
            <>
              Usage refresh complete.{" "}
              {announcement.results.map(({ key, name, snapshot }) => {
                const latest =
                  snapshot.removed || !snapshot.status
                    ? undefined
                    : snapshot.accountId
                      ? { ...snapshot.status, account_id: snapshot.accountId }
                      : snapshot.status;
                return (
                  <span key={key}>
                    {name && `${name}, `}
                    {latest && snapshot.usage && latest.status === "ready" ? (
                      <AgentUsageSummary
                        reading={snapshot.usage}
                        now={announcement.now}
                        model={model}
                        meter="announcement"
                      />
                    ) : (
                      <CodexAccountUsage
                        agent={latest}
                        usage={{
                          now: announcement.now,
                          reading: () => undefined,
                        }}
                        model={model}
                        meter="announcement"
                      />
                    )}
                    .{" "}
                  </span>
                );
              })}
            </>
          );
        })()}
      </div>
      {current ? (
        <CodexAccountUsage
          agent={current.agent}
          usage={liveUsage}
          model={model}
          meter="detail"
        />
      ) : (
        <div className="flex flex-col gap-1">
          {rows.map(({ id, name, agent }) => (
            <Button
              type="button"
              key={id}
              variant="ghost"
              size="compact-wrap"
              className="w-full justify-start text-left"
              onClick={() => {
                refreshRequest.current++;
                onView(id);
              }}
            >
              <span className="mr-auto min-w-0 wrap-anywhere">{name}</span>
              <CodexAccountUsage
                agent={agent}
                usage={liveUsage}
                model={model}
                meter="comparison"
              />
              <ChevronRight aria-hidden />
            </Button>
          ))}
        </div>
      )}
    </DialogShell>
  );
}
