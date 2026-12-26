import { Tooltip } from "@/components/ui/tooltip";
import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { DialogShell } from "@/components/ui/dialog-shell";
import { IconButton } from "@/components/ui/icon-button";
import { FailureAlert } from "@/components/ui/failure-alert";
import { SegmentedControl } from "@/components/ui/segmented-control";
import { AgentFace } from "@/features/agents/AgentFace";
import { agentsClient } from "@/features/agents/client";
import {
  changeLines,
  type Line,
  type Names,
} from "@/features/agents/change-lines";
import {
  proposalsClient,
  type AppliedChange,
  type ProfileChanges,
  type ProposedChange,
  type Revision,
} from "@/features/agents/proposals-client";
import { TextChanges } from "@/features/agents/TextChanges";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { dayLabel, formatTime, plural } from "@/lib/format";
import type { useRevisions } from "@/features/agents/revisions";
import "@/features/agents/proposals.css";

const WHO: Record<Revision["cause"], string> = {
  edit: "You",
  automation_editor: "In Automations",
  proposal: "Accepted suggestion",
  restore: "Restore",
};

/** What `after` sets differently from `before`. */
function changed(
  before: ProposedChange | undefined,
  after: ProposedChange,
  names: Names,
): (Line & { was: string })[] {
  const old = before ? changeLines(before, names) : [];
  return changeLines(after, names).flatMap((line) => {
    const was = old.find((other) => other.label === line.label)?.text ?? "";
    return was === line.text ? [] : [{ ...line, was }];
  });
}

const listed = (words: string[]) =>
  words.length > 1
    ? `${words.slice(0, -1).join(", ")} and ${words.at(-1)}`
    : words.join("");

/** What the list calls a setting, where the form calls it otherwise. */
const FIELD: Record<string, string> = {
  "Runs with": "Model",
  "Can ask": "Access",
};

/** A version that changed one setting, in a few words. */
function titleOf({ label, text, was }: Line & { was: string }): string {
  if (label === "Name") return `${was} to ${text}`;
  if (label === "Runs with") return "Changed model";
  if (label === "Can ask")
    return text === "Nobody" ? "Changed access" : `Can ask ${text} for advice`;
  return `Changed ${label.toLowerCase()}`;
}

/** One setting of the profile, from the change that replaced the one before. */
function versionsOf(
  current: ProposedChange,
  revisions: readonly Revision[],
  names: Names,
) {
  const states = [current, ...revisions.map((item) => item.configuration)];
  return states.map((state, index) => {
    const replaced = revisions[index];
    const lines = replaced ? changed(states[index + 1], state, names) : [];
    const first = lines[0];
    return {
      state,
      lines,
      at: replaced?.replaced_at,
      // What restoring this setting asks for.
      restore: revisions[index - 1]?.id,
      who: replaced ? WHO[replaced.cause] : "",
      fields: listed(lines.map((line) => FIELD[line.label] ?? line.label)),
      title: !replaced
        ? "Earliest kept version"
        : lines.length === 1 && first
          ? titleOf(first)
          : lines.length
            ? `Changed ${listed(lines.map((line) => line.label.toLowerCase()))}`
            : "Saved",
    };
  });
}
type Version = ReturnType<typeof versionsOf>[number];

/** "Today", "Yesterday", then the month and day. */
function day(at: string): string {
  const near = dayLabel(at);
  if (near === "Today" || near === "Yesterday") return near;
  const then = new Date(at);
  return then.toLocaleDateString(undefined, {
    month: "long",
    day: "numeric",
    ...(then.getFullYear() !== new Date().getFullYear()
      ? { year: "numeric" }
      : {}),
  });
}
const stamp = (at: string) => `${day(at)}, ${formatTime(new Date(at))}`;

/**
 * The way back to earlier settings: every kept version with what it changed.
 * An Agent with a single earlier version compares the two and puts the earlier
 * one into the form, where nothing is saved until the person saves.
 */
export function ChangeHistory({
  open,
  onOpenChange,
  targetId,
  history,
  current,
  names,
  onRestored,
  onReview,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  targetId: string;
  history: ReturnType<typeof useRevisions>;
  current: ProposedChange;
  names: Names;
  onRestored?: (applied: AppliedChange) => void;
  onReview?: (changes: ProfileChanges) => void;
}) {
  const { revisions, failure, load } = history;
  // An Agent's settings reach the Automations that run it.
  const [runs, setRuns] = useState<string[]>([]);
  const agentId = current.kind === "agent" ? current.agent_id : null;
  useEffect(() => {
    if (!agentId) return;
    let live = true;
    agentsClient.automations(agentId).then(
      (found) => live && setRuns(found),
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [agentId]);
  const [picked, setPicked] = useState(0);
  const [view, setView] = useState<"changes" | "full">("changes");
  const [busy, setBusy] = useState(false);
  const [refused, setRefused] = useState<FailureDescription | null>(null);
  const versions = versionsOf(current, revisions, names);
  const version = versions[picked] ?? versions[0];
  const earlier =
    onReview && revisions.length === 1 && current.kind === "agent"
      ? revisions[0]?.configuration
      : undefined;

  const restore = (id: string) => {
    setBusy(true);
    setRefused(null);
    proposalsClient.restore(id).then(
      (applied) => {
        setBusy(false);
        setPicked(0);
        load();
        onOpenChange(false);
        onRestored?.(applied);
      },
      (error: unknown) => {
        setBusy(false);
        setRefused(describeFailure(error, "restore that version"));
      },
    );
  };

  const shown = refused ?? failure;
  const error = shown && <FailureAlert size="compact" failure={shown} />;
  const frame = {
    open,
    onOpenChange,
    title: current.kind === "agent" ? "Profile history" : "Automation history",
    busy,
    ...(error && { error }),
  };

  if (earlier?.kind === "agent" && current.kind === "agent") {
    const others = changed(earlier, current, names).filter(
      ({ label }) => !ON_CARD.has(label),
    );
    return (
      <DialogShell
        {...frame}
        variant="centered"
        size="sm"
        primaryLabel="Review previous version"
        blockedReason={null}
        footerNote={null}
        onSubmit={() => {
          onOpenChange(false);
          onReview?.(earlier.changes);
        }}
      >
        {/* One block, so the cards' margins meet as drawn. */}
        <div>
          <Card
            label="Current"
            id={targetId}
            changes={current.changes}
            others={others}
          />
          <Card
            label="Previous version"
            id={targetId}
            changes={earlier.changes}
            others={others.map(({ label, was }) => ({ label, text: was }))}
          />
          <p className="agent-hint agent-history-note">
            You can check the previous version before saving.
          </p>
        </div>
      </DialogShell>
    );
  }

  const inUse = version?.restore === undefined;
  // "Full text" of a profile change is the instructions it left. The first
  // version changed nothing, so it lists everything.
  const prose =
    current.kind === "agent" && version?.lines.length
      ? changeLines(version.state, names).find(
          ({ label }) => label === "Instructions",
        )?.text
      : undefined;
  return (
    <Dialog open={open} onOpenChange={(next) => !busy && onOpenChange(next)}>
      {/* Two panes with their own header and footer, which DialogShell's one
          footer cannot draw. */}
      <DialogContent
        size="lg"
        variant="flush"
        showCloseButton={false}
        surface="centered"
        data-agent-history=""
      >
        <header className="agent-history-head">
          <DialogTitle>{frame.title}</DialogTitle>
          <DialogDescription className="sr-only">
            Earlier versions and what each changed.
          </DialogDescription>
          <DialogClose asChild>
            <IconButton label="Close" size="icon-control" disabled={busy}>
              <DesktopIcon name="X" />
            </IconButton>
          </DialogClose>
        </header>
        <div className="agent-history">
          <VersionList versions={versions} picked={picked} onPick={setPicked} />
          {version && (
            <section
              className="agent-history-version"
              aria-label={version.title}
            >
              <header>
                <div>
                  <h3>{version.title}</h3>
                  <p className="agent-hint">
                    {[version.who, version.at && stamp(version.at)]
                      .filter(Boolean)
                      .join(" · ")}
                  </p>
                </div>
                <SegmentedControl
                  aria-label="Show"
                  className="auto-cols-max"
                  value={version.lines.length ? view : "full"}
                  onValueChange={setView}
                  options={[
                    {
                      value: "changes",
                      label: "Changes",
                      disabled: !version.lines.length,
                    },
                    { value: "full", label: "Full text" },
                  ]}
                />
              </header>
              <div className="agent-history-text">
                {view === "changes" && version.lines.length ? (
                  version.lines.map((line) => (
                    <div key={line.label}>
                      {version.lines.length > 1 && <h4>{line.label}</h4>}
                      <TextChanges before={line.was} after={line.text} />
                    </div>
                  ))
                ) : prose ? (
                  <p className="agent-history-prose">{prose}</p>
                ) : (
                  <dl>
                    {changeLines(version.state, names).map(
                      ({ label, text }) => (
                        <div key={label}>
                          <dt>{label}</dt>
                          <dd>{text || "Empty"}</dd>
                        </div>
                      ),
                    )}
                  </dl>
                )}
              </div>
              {error && <div className="agent-history-error">{error}</div>}
              <footer>
                <span className="agent-hint">
                  {inUse
                    ? "This is the version in use."
                    : `${plural(picked, "newer change")} will be kept in the history.`}
                  {!inUse && runs.length > 0 && (
                    <> Also used by {listed(runs)}, from the next run.</>
                  )}
                </span>
                <Button
                  variant="edge"
                  size="control"
                  disabled={inUse}
                  busy={busy}
                  onClick={() => version.restore && restore(version.restore)}
                >
                  {inUse ? "In use" : "Restore this version"}
                </Button>
              </footer>
            </section>
          )}
        </div>
      </DialogContent>
    </Dialog>
  );
}

function VersionList({
  versions,
  picked,
  onPick,
}: {
  versions: Version[];
  picked: number;
  onPick: (index: number) => void;
}) {
  const days: { day: string; items: (Version & { index: number })[] }[] = [];
  versions.forEach((version, index) => {
    const on = version.at ? day(version.at) : "Before that";
    const last = days.at(-1);
    if (last?.day === on) last.items.push({ ...version, index });
    else days.push({ day: on, items: [{ ...version, index }] });
  });
  return (
    <nav className="agent-history-list" aria-label="Versions">
      {days.map(({ day, items }) => (
        <section key={day} aria-label={day}>
          <h3>
            {day}
            <span>{items.length}</span>
          </h3>
          {items.map((item) => (
            <button
              key={item.index}
              type="button"
              aria-current={item.index === picked || undefined}
              onClick={() => onPick(item.index)}
            >
              <span>
                <Tooltip content={item.title} overflowOnly>
                  <strong>{item.title}</strong>
                </Tooltip>
                <small>
                  {[item.fields, item.who].filter(Boolean).join(" · ")}
                </small>
              </span>
              {item.at && (
                <time dateTime={item.at}>{formatTime(new Date(item.at))}</time>
              )}
            </button>
          ))}
        </section>
      ))}
    </nav>
  );
}

/** What a card shows of a profile whether or not it differs. */
const ON_CARD = new Set(["Name", "Handle", "Avatar", "Instructions"]);

function Card({
  label,
  id,
  changes,
  others,
}: {
  label: string;
  id: string;
  changes: ProfileChanges;
  /** The other settings in which the two versions differ. */
  others: Line[];
}) {
  return (
    <div className="agent-history-card">
      <small>{label}</small>
      <p>
        <AgentFace agent={{ id, avatar: changes.avatar ?? "" }} size={28} />
        <strong>{changes.name}</strong>
        <small>@{changes.handle}</small>
      </p>
      <pre>{changes.instructions || "No instructions."}</pre>
      {others.map((line) => (
        <div key={line.label} className="agent-hint">
          {line.label}: {line.text || "Empty"}
        </div>
      ))}
    </div>
  );
}
