import { useId, useRef, useState, type RefObject } from "react";
import { ChevronRight } from "lucide-react";
import { RefreshCw } from "@/features/settings/icons";
import { Button } from "@/components/ui/button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { DialogShell } from "@/components/ui/dialog-shell";
import type { CodexAccount, HarnessStatus } from "@/features/chats/client";
import {
  namedAccountAgent,
  useAgentChecks,
  useTrackedCodexAccounts,
} from "@/features/settings/agent-checks";
import { AgentUsageSummary, CodexAccountUsage } from "./AgentUsageSummary";
import { readUsageSnapshot, type useAgentUsage } from "./agent-usage";
import "./usage-dialog.css";

type Usage = ReturnType<typeof useAgentUsage>;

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
  const { checks, refresh, isInvalidated } = useAgentChecks({
    readOnShow: false,
  });
  const [announcement, setAnnouncement] = useState<
    Awaited<ReturnType<typeof readUsageSnapshot>> | "pending" | "failed" | null
  >(null);
  const busy = checks.forcing || announcement === "pending";
  const profiles = useTrackedCodexAccounts([]);
  const rows = [
    {
      id: "system",
      name: system?.id === "codex" || accounts ? "System login" : system?.name,
      agent: system,
    },
    ...(accounts ?? []).map(({ id, name }) => ({
      id,
      name,
      agent: namedAccountAgent(id, profiles),
    })),
  ];
  const current = rows.find((row) => row.id === view);
  return (
    <DialogShell
      size="sm"
      open
      onOpenChange={(open) => {
        if (!open) onView(null);
      }}
      title={current ? `${current.name} usage` : "Codex usage"}
      primaryLabel={busy ? "Refreshing…" : "Force refresh"}
      primaryIcon={<RefreshCw aria-hidden size={14} />}
      blockedReason={null}
      busy={busy}
      onSubmit={() => {
        if (busy) return;
        setAnnouncement("pending");
        void refresh(true)
          .then(async (ok) =>
            setAnnouncement(ok ? await readUsageSnapshot() : "failed"),
          )
          .catch(() => setAnnouncement("failed"));
      }}
      cancelLabel="Close"
      error={
        checks.phase === "failed" && (
          <FailureAlert failure={checks.failure} size="compact" />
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
            onClick={() => onView("all")}
          >
            All accounts
          </Button>
        )
      }
    >
      <div role="status" className="sr-only">
        {announcement &&
          announcement !== "pending" &&
          (announcement === "failed" ? (
            "Usage refresh failed."
          ) : (
            <>
              Usage refresh complete.{" "}
              {(current ? [current] : rows).map(({ id, name, agent }) => {
                const accountId = id === "system" ? undefined : id;
                const harnessId = agent?.id ?? "codex";
                const checked = accountId
                  ? agent
                  : checks.harnesses.find(({ id }) => id === harnessId);
                const invalidated =
                  !checked && isInvalidated(harnessId, accountId);
                const latest = invalidated ? undefined : (checked ?? agent);
                const reading =
                  invalidated || (accountId && profiles.get(accountId)?.removed)
                    ? undefined
                    : announcement.reading(
                        harnessId,
                        accountId,
                        Math.max(
                          agent?.usage_generation ?? 0,
                          latest?.usage_generation ?? 0,
                        ),
                      );
                return (
                  <span key={id}>
                    {name && `${name}, `}
                    {reading ? (
                      <AgentUsageSummary
                        reading={reading}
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
          ))}
      </div>
      {current ? (
        <CodexAccountUsage
          agent={current.agent}
          usage={usage}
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
              onClick={() => onView(id)}
            >
              <span className="mr-auto min-w-0 wrap-anywhere">{name}</span>
              <CodexAccountUsage
                agent={agent}
                usage={usage}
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
