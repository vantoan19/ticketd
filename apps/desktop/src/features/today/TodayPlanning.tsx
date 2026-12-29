import { useContext, useEffect, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useStatusLine } from "@/components/ui/use-status-line";
import { AgentFace } from "@/features/agents/AgentFace";
import { HarnessMark } from "@/features/chats/HarnessMark";
import {
  useAgentChecks,
  useHarnessTargets,
} from "@/features/chats/harness-store";
import {
  rememberedHarness,
  rememberedPick,
} from "@/features/chats/harness-selection";
import { agentPageId } from "@/features/settings/settings-sections";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  planningClient,
  todayClient,
  type DaySuggestion,
  type PlanningSettings,
  type PlanningPlace,
  type TodayRecipient,
} from "@/lib/api/today";
import { SettingsNavigation } from "@/lib/settings-navigation";
import { read, useRead, useWrote } from "@/lib/workspace-reads";
import type { GiveChoice } from "./use-today-recipients";
import { useTodaySend } from "./use-today-send";
import { TodayPlanningConversation } from "./TodayPlanningConversation";

const planningRead = read({
  key: "today-planning",
  call: (day: string) => planningClient.view(day),
  failure: "read planning suggestions",
});

function planningFace(choice: GiveChoice | undefined) {
  if (!choice) return null;
  return choice.to.kind === "app" ? (
    <HarnessMark harness={choice.harness} name={choice.name} decorative />
  ) : (
    <AgentFace
      agent={{ id: choice.to.id, avatar: choice.avatar ?? "" }}
      size={24}
    />
  );
}

const same = (a: TodayRecipient | null | undefined, b: TodayRecipient) =>
  a?.kind === b.kind && a.id === b.id;

export type PlanningChoice = GiveChoice & {
  unavailable?: string;
  fixes?: "signed_out" | "incompatible";
  resets?: number;
};

export function TodayPlanningPicker({
  helper,
  choices,
  settings,
  onChange,
  onNewAgent,
  onOpenChat,
  compact = false,
}: {
  helper: PlanningChoice;
  choices: PlanningChoice[];
  settings: PlanningSettings;
  onChange: (settings: PlanningSettings) => void;
  onNewAgent?: (() => void) | undefined;
  onOpenChat?: (() => void) | undefined;
  compact?: boolean;
}) {
  const select = (choice: GiveChoice) =>
    onChange({
      ...settings,
      helper: choice.to,
      fallback_app: choice.harness,
      weekday: settings.weekday && choice.harness !== "antigravity",
    });
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          type="button"
          variant="ghost"
          size="sm"
          aria-label={`Who helps you plan? ${helper.name}`}
        >
          {planningFace(helper)}
          {!compact && helper.name}
          <DesktopIcon name="ChevronDown" size={12} />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start">
        <DropdownMenuLabel>Who helps you plan?</DropdownMenuLabel>
        {(["agent", "app"] as const).map((kind) => (
          <div key={kind}>
            {kind === "app" &&
              choices.some((choice) => choice.to.kind === "agent") && (
                <DropdownMenuSeparator />
              )}
            {choices
              .filter((choice) => choice.to.kind === kind)
              .map((choice) => (
                <DropdownMenuItem
                  key={choice.to.id}
                  disabled={Boolean(choice.unavailable)}
                  onSelect={() => select(choice)}
                >
                  {planningFace(choice)}
                  <span className="min-w-0 wrap-anywhere">
                    {choice.name}{" "}
                    <span className="text-muted-foreground">
                      {choice.unavailable ?? choice.description}
                    </span>
                  </span>
                  {same(helper.to, choice.to) && (
                    <DesktopIcon name="Check" size={14} className="ms-auto" />
                  )}
                </DropdownMenuItem>
              ))}
          </div>
        ))}
        {onNewAgent && (
          <DropdownMenuItem onSelect={onNewAgent}>New Agent…</DropdownMenuItem>
        )}
        <DropdownMenuSeparator />
        <DropdownMenuItem
          disabled={helper.harness === "antigravity"}
          onSelect={() =>
            onChange({
              ...settings,
              helper: helper.to,
              fallback_app: helper.harness,
              weekday: !settings.weekday,
            })
          }
        >
          {helper.harness === "antigravity"
            ? "Antigravity only helps when you ask"
            : settings.weekday
              ? "Suggest only when I ask"
              : `Suggest every weekday at ${weekdayTime(settings.weekday_minute)}`}
        </DropdownMenuItem>
        {onOpenChat && (
          <DropdownMenuItem onSelect={onOpenChat}>
            Open Chat with {helper.name}
          </DropdownMenuItem>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

function weekdayTime(minute: number) {
  return new Intl.DateTimeFormat(undefined, {
    hour: "numeric",
    minute: "2-digit",
    timeZone: "UTC",
  }).format(new Date(minute * 60_000));
}

export function TodayPlanning({
  day,
  recipients,
  onNewAgent,
  onOpenChat,
  place = "today",
  render,
}: {
  day: string;
  place?: PlanningPlace;
  render?: (suggestions: ReactNode, conversation: ReactNode) => ReactNode;
  recipients: GiveChoice[];
  onNewAgent?: (() => void) | undefined;
  onOpenChat?: ((id: string) => void) | undefined;
}) {
  const result = useRead(planningRead, day);
  const settingsNavigation = useContext(SettingsNavigation);
  const { checks } = useAgentChecks({ checkSignInOnFocus: true });
  const targets = useHarnessTargets();
  const [issue, setIssue] = useState<string>();
  const [continuing, setContinuing] = useState(false);
  const [now, setNow] = useState(Date.now);
  const data = result.value;
  const settings = data?.settings;
  const turn = data?.turn;
  const working = turn?.state === "working";
  const retry = result.retry;
  const wrote = useWrote();
  const delay = useTodaySend();
  const line = useStatusLine();

  // Native planning output is device-local and may change while the Workspace has no writes.
  useEffect(() => {
    const timer = window.setInterval(
      () => {
        setNow(Date.now());
        void retry();
      },
      working ? 750 : 10_000,
    );
    return () => window.clearInterval(timer);
  }, [retry, working]);

  const choices: PlanningChoice[] = recipients.map((choice) => {
    const status = checks.harnesses.find(({ id }) => id === choice.harness);
    const usage = targets.get(choice.harness)?.usage?.observation;
    const resets = usage?.windows.find(
      (item) =>
        item.used_percent >= 100 &&
        item.resets_at !== null &&
        item.resets_at * 1_000 > now,
    )?.resets_at;
    const fixes =
      status?.status === "not_signed_in"
        ? "signed_out"
        : status?.status === "incompatible"
          ? "incompatible"
          : undefined;
    const unavailable =
      fixes === "signed_out"
        ? "Signed out"
        : fixes === "incompatible"
          ? "Needs an update"
          : status?.status === "not_installed"
            ? "Not installed"
            : status?.status === "unavailable"
              ? "Not available"
              : resets
                ? "Usage limit reached"
                : undefined;
    return {
      ...choice,
      ...(resets && { resets }),
      ...(fixes && { fixes }),
      ...(unavailable && { unavailable }),
    };
  });
  const appChoices = choices.filter((choice) => choice.to.kind === "app");
  const choice = choices.find((item) => same(settings?.helper, item.to));
  const fallback = appChoices.find(
    (item) => item.to.id === (settings?.fallback_app ?? rememberedHarness()),
  );
  const helper =
    choice ??
    fallback ??
    appChoices.find((item) => !item.unavailable) ??
    choices.find((item) => !item.unavailable);
  const replacement = appChoices.find(
    (item) =>
      item.harness !== helper?.harness &&
      !item.unavailable &&
      ["claude-code", "codex"].includes(item.harness) &&
      checks.harnesses.some(
        (status) => status.id === item.harness && status.usable,
      ),
  );
  if (!data || !settings || !helper) return render?.(null, null) ?? null;
  if (!settings.helper && !choices.some((item) => !item.unavailable) && !turn)
    return render?.(null, null) ?? null;

  async function start(recipient = helper) {
    if (!recipient || !settings || continuing) return;
    setIssue(undefined);
    if (!navigator.onLine) {
      setIssue("You’re offline.");
      return;
    }
    setContinuing(true);
    try {
      if (!settings.helper) {
        await planningClient.settings({
          ...settings,
          helper: recipient.to,
          fallback_app: recipient.harness,
        });
      }
      await planningClient.start(recipient.to);
    } catch (reason) {
      setIssue(describeFailure(reason, "get suggestions").sentence);
    } finally {
      await retry();
      setContinuing(false);
    }
  }

  async function change(next: PlanningSettings) {
    setContinuing(true);
    setIssue(undefined);
    try {
      if (
        working &&
        !turn?.message &&
        !same(settings?.helper, next.helper ?? helper!.to)
      )
        await planningClient.stop(day);
      await planningClient.settings(next);
      if (
        working &&
        !turn?.message &&
        next.helper &&
        !same(settings?.helper, next.helper)
      )
        await planningClient.start(next.helper);
    } catch (reason) {
      setIssue(describeFailure(reason, "change who helps").sentence);
    } finally {
      await retry();
      setContinuing(false);
    }
  }

  async function dismiss() {
    if (!turn) return;
    await planningClient.dismiss(turn.id);
    await retry();
  }

  function recipientFor(suggestion: DaySuggestion) {
    const recipient = suggestion.recipient?.replace(/^@/, "").toLowerCase();
    return choices.find(
      (choice) =>
        recipient &&
        [choice.to.id, choice.handle, choice.name].some(
          (value) => value?.toLowerCase() === recipient,
        ),
    );
  }

  const suggestions = data.suggestions.filter(
    (item) =>
      !item.recipient ||
      Boolean(recipientFor(item) && !recipientFor(item)?.unavailable),
  );
  function accept(items: DaySuggestion[]) {
    delay.schedule({
      message:
        items.length > 1
          ? `Accepted ${items.length} suggestions`
          : "Accepted suggestion",
      onError: (reason) =>
        setIssue(describeFailure(reason, "accept the suggestion").sentence),
      async send() {
        const before = await planningClient.view(day);
        const current = items.filter((item) =>
          before.suggestions.some(({ id }) => id === item.id),
        );
        if (current.length !== items.length)
          throw new Error("A suggestion changed before it could be accepted.");
        for (const item of current) {
          const recipient = recipientFor(item);
          if (item.recipient && (!recipient || recipient.unavailable)) continue;
          const row =
            item.row ??
            (
              await todayClient.write(
                { operation: "add", target: item.target, day: { date: day } },
                item.id,
              )
            ).todo.id;
          if (recipient) {
            await todayClient.give({
              request_id: item.id,
              row,
              earlier_chat: null,
              to: recipient.to,
              ...rememberedPick(recipient.harness),
            });
          }
          await planningClient.decide(item.id, true);
        }
        await wrote();
        await retry();
      },
    });
  }

  const answered =
    turn?.state === "finished" && turn.suggested && !turn.question;
  const openChat =
    turn && onOpenChat ? () => onOpenChat(turn.chat_id) : undefined;
  const picker = (
    <TodayPlanningPicker
      helper={helper}
      choices={choices}
      settings={settings}
      onChange={(next) => void change(next)}
      onNewAgent={onNewAgent}
      onOpenChat={openChat}
    />
  );
  const limit = turn?.state === "limit" || helper.resets;
  const resets = data.resets_at ?? helper.resets;
  const resetText = resets
    ? ` It resets ${new Intl.DateTimeFormat(undefined, { weekday: "long", hour: "numeric", minute: "2-digit" }).format(new Date(resets * 1_000))}.`
    : "";
  const lineText = working
    ? now / 1_000 - turn.started_at > 30
      ? "Still looking. With many tickets this can take a minute…"
      : (data.step ?? "Looking at your tickets…")
    : (issue ??
      (limit
        ? `${helper.name} reached your usage limit.${resetText}`
        : helper.unavailable
          ? `${helper.name} · ${helper.unavailable}`
          : turn?.state === "failed"
            ? `${helper.name} stopped with an error.`
            : turn?.state === "interrupted"
              ? `ticketd closed while ${helper.name} was looking.`
              : turn?.state === "finished"
                ? (turn.question ?? `${helper.name} has nothing to add today.`)
                : "can suggest what else to do today."));
  const helperButton =
    helper.fixes && settingsNavigation ? (
      <Button
        variant="outline"
        size="sm"
        onClick={() => settingsNavigation(agentPageId(helper.harness))}
      >
        {helper.fixes === "signed_out" ? "Sign in" : "Update"}
      </Button>
    ) : undefined;
  const suggestionPanel = !settings.hidden && place === "today" && (
    <section aria-label="Day suggestions" className="mt-8 empty:hidden">
      {suggestions.length > 0 && (
        <>
          <header className="flex flex-wrap items-start justify-between gap-2">
            <div>
              <h3 className="text-sm font-medium">
                {suggestions[0]?.helper_name} suggests
              </h3>
              <p className="text-xs text-muted-foreground">
                Agents work in the background. What they finish comes back here.
              </p>
            </div>
            {suggestions.length > 1 && (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={delay.pending}
                onClick={() => accept(suggestions)}
              >
                Yes to all {suggestions.length}
              </Button>
            )}
          </header>
          <ul className="divide-y">
            {suggestions.map((item) => {
              const recipient = recipientFor(item);
              return (
                <li
                  key={item.id}
                  className="flex flex-wrap items-center gap-3 py-2"
                >
                  {planningFace(recipient)}
                  <div className="min-w-0 flex-1 wrap-anywhere">
                    <p className="text-sm">{item.title}</p>
                    <p className="text-xs text-muted-foreground">
                      {item.reason}
                    </p>
                  </div>
                  <Button
                    type="button"
                    variant="outline"
                    size="sm"
                    disabled={delay.pending}
                    onClick={() => accept([item])}
                  >
                    {recipient
                      ? `Give to ${recipient.name}`
                      : "Add to your to-dos"}
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    disabled={delay.pending}
                    aria-label={`Skip ${item.title}`}
                    onClick={() =>
                      void planningClient
                        .decide(item.id, false)
                        .then(async () => {
                          await retry();
                          line.show({ message: "Skipped" });
                        })
                        .catch((error) =>
                          setIssue(
                            describeFailure(error, "skip the suggestion")
                              .sentence,
                          ),
                        )
                    }
                  >
                    <DesktopIcon name="X" size={14} />
                  </Button>
                </li>
              );
            })}
          </ul>
        </>
      )}
      {!turn?.message &&
        !turn?.question &&
        (suggestions.length === 0 || working || issue) &&
        turn?.state !== "dismissed" &&
        (!answered || issue) && (
          <div className="flex flex-wrap items-center gap-x-2 gap-y-1 border-y py-2">
            {picker}
            <p
              className="min-w-0 flex-1 basis-44 wrap-anywhere text-sm"
              aria-live="polite"
            >
              {lineText}
            </p>
            {working ? (
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={continuing}
                onClick={() =>
                  void planningClient
                    .stop(day)
                    .then(() => retry())
                    .catch((error) =>
                      setIssue(
                        describeFailure(error, "stop planning").sentence,
                      ),
                    )
                }
              >
                Stop
              </Button>
            ) : limit ? (
              replacement && (
                <Button
                  variant="outline"
                  size="sm"
                  disabled={continuing}
                  onClick={() => void start(replacement)}
                >
                  Ask {replacement.name}
                </Button>
              )
            ) : helper.unavailable ? (
              helperButton
            ) : turn?.state === "finished" && !issue ? (
              <Button
                variant="ghost"
                size="icon"
                aria-label="Close suggestions"
                onClick={() =>
                  void dismiss().catch((error) =>
                    setIssue(
                      describeFailure(error, "close suggestions").sentence,
                    ),
                  )
                }
              >
                <DesktopIcon name="X" size={14} />
              </Button>
            ) : (
              <>
                {turn?.state === "failed" && openChat && (
                  <Button variant="ghost" size="sm" onClick={openChat}>
                    Open Chat
                  </Button>
                )}
                <Button
                  variant="outline"
                  size="sm"
                  disabled={continuing}
                  onClick={() => void start()}
                >
                  {turn?.state === "failed" ||
                  turn?.state === "interrupted" ||
                  issue
                    ? "Try again"
                    : "Get suggestions"}
                </Button>
              </>
            )}
          </div>
        )}
    </section>
  );
  const conversation = (
    <TodayPlanningConversation
      data={data}
      helper={helper}
      replacement={replacement}
      place={place}
      picker={
        <TodayPlanningPicker
          helper={helper}
          choices={choices}
          settings={settings}
          onChange={(next) => void change(next)}
          onNewAgent={onNewAgent}
          onOpenChat={openChat}
          compact
        />
      }
      responder={
        choices.find((choice) => same(turn?.helper, choice.to)) ?? helper
      }
      speaker={planningFace(
        choices.find((choice) => same(turn?.helper, choice.to)) ?? helper,
      )}
      onOpenChat={openChat}
      refresh={async () => {
        await retry();
      }}
    />
  );
  return render ? (
    render(suggestionPanel, conversation)
  ) : (
    <>
      {suggestionPanel}
      {conversation}
    </>
  );
}
