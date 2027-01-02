import { useEffect, useId, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectSeparator,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Tooltip } from "@/components/ui/tooltip";
import type {
  Outcome,
  OutcomeStepEntries,
  OutcomeTarget,
} from "@/lib/api/workflow-contract";
import { moved } from "./drag";
import { ColorIcon } from "./StepPanels";
import { StatusIcon } from "@/features/tickets/StatusIcon";
import type { Step } from "./steps";

type Draft = {
  outcomes: Outcome[];
  only_outcomes: boolean;
  always_asks?: boolean;
};

const specialTargets = [
  { value: "needs_info", name: "Needs info", hint: "Waits for an answer" },
  { value: "duplicate", name: "Duplicate", hint: "Links the first report" },
] as const;

function targetKey(target: OutcomeTarget) {
  return target.kind === "step" ? `step:${target.id}` : target.kind;
}

export function StepOutcomes({
  item,
  steps,
  busy,
  save,
  focusOutcome,
  reviewsOnce = false,
  auto = false,
}: {
  /** Saves each change by itself, as a template's draft does. */
  auto?: boolean;
  /** A Plan can be reviewed once, so a review step can still ask you. */
  reviewsOnce?: boolean | undefined;
  item: Step & OutcomeStepEntries;
  steps: readonly Step[];
  busy: boolean;
  focusOutcome?: { id: string } | undefined;
  save: (entries: Draft, saved: () => void) => void;
}) {
  const heading = useId();
  const namesById = useRef(new Map<string, HTMLInputElement>());
  useEffect(() => {
    if (!focusOutcome) return;
    const frame = requestAnimationFrame(() =>
      namesById.current.get(focusOutcome.id)?.focus(),
    );
    return () => cancelAnimationFrame(frame);
  }, [focusOutcome]);
  const [draft, setDraft] = useState<Draft>();
  const focusName = useRef<string | null>(null);
  const outcomes = draft?.outcomes ?? item.outcomes ?? [];
  const only = draft?.only_outcomes ?? item.only_outcomes ?? false;
  const asks = draft?.always_asks ?? item.always_asks ?? false;
  const asksShown =
    item.kind === "In review" && (reviewsOnce || Boolean(item.always_asks));
  const destinations = steps.filter((step) => step.id && step.id !== item.id);
  const names = outcomes.map(({ name }) => name.trim().toLowerCase());
  const valid =
    names.every(Boolean) &&
    new Set(names).size === names.length &&
    outcomes.every(({ to }) => to.kind !== "step" || to.id !== "");
  const changed =
    draft !== undefined &&
    (only !== Boolean(item.only_outcomes) ||
      asks !== Boolean(item.always_asks) ||
      JSON.stringify(outcomes) !== JSON.stringify(item.outcomes ?? []));

  function commit(next: Draft) {
    const names = next.outcomes.map(({ name }) => name.trim().toLowerCase());
    if (
      !names.every(Boolean) ||
      new Set(names).size !== names.length ||
      next.outcomes.some(({ to }) => to.kind === "step" && to.id === "")
    )
      return;
    save(
      {
        ...next,
        outcomes: next.outcomes.map((outcome) => ({
          ...outcome,
          name: outcome.name.trim(),
        })),
      },
      () => setDraft(undefined),
    );
  }

  function change(next: Draft) {
    setDraft(next);
    if (auto) commit(next);
  }

  /** `typing` is a name still being written: it is saved on leaving the box. */
  function replace(next: Outcome[], typing = false) {
    const changed = { ...draft, outcomes: next, only_outcomes: only };
    setDraft(changed);
    if (auto && !typing) commit(changed);
  }

  function update(id: string, patch: Partial<Pick<Outcome, "name" | "to">>) {
    replace(
      outcomes.map((outcome) =>
        outcome.id === id ? { ...outcome, ...patch } : outcome,
      ),
      patch.to === undefined,
    );
  }

  const addButton = (
    <Button
      variant="ghost"
      size={auto ? "compact" : "sm"}
      className="self-start"
      disabled={busy || outcomes.length >= 20}
      onClick={() => {
        const id = crypto.randomUUID();
        focusName.current = id;
        replace([...outcomes, { id, name: "", to: { kind: "step", id: "" } }]);
      }}
    >
      <DesktopIcon name="Plus" data-icon="inline-start" />
      Add an outcome
    </Button>
  );

  const nameBox = (outcome: Outcome, number: number) => (
    <Input
      variant="inline"
      className="h-8"
      ref={(node) => {
        if (node) namesById.current.set(outcome.id, node);
        else namesById.current.delete(outcome.id);
        if (node && focusName.current === outcome.id) {
          focusName.current = null;
          node.focus();
        }
      }}
      aria-label={`Outcome ${number} name`}
      placeholder="Outcome name"
      value={outcome.name}
      onBlur={() => {
        if (auto && draft) commit(draft);
      }}
      disabled={busy}
      onChange={(event) =>
        update(outcome.id, { name: event.currentTarget.value })
      }
    />
  );

  const destinationSelect = (outcome: Outcome, number: number) => {
    const key = targetKey(outcome.to);
    const destination = destinations.find(({ id }) => key === `step:${id}`);
    const missing = key.startsWith("step:") && key !== "step:" && !destination;
    const specialName = specialTargets.find(({ value }) => value === key)?.name;
    return (
      <Select
        value={key === "step:" ? "" : key}
        disabled={busy}
        onValueChange={(value) =>
          update(outcome.id, {
            to:
              value === "needs_info" || value === "duplicate"
                ? { kind: value }
                : { kind: "step", id: value.slice("step:".length) },
          })
        }
      >
        <SelectTrigger
          size="compact"
          variant="filled"
          aria-label={`Outcome ${number} leads to`}
        >
          <SelectValue placeholder="Choose destination">
            {destination ? (
              <>
                <ColorIcon item={destination} />
                <span className="wf-outcome-destination">
                  {destination.name}
                </span>
              </>
            ) : specialName && auto ? (
              <>
                <StatusIcon
                  status={key === "duplicate" ? "Duplicate" : "Todo"}
                  color={key === "duplicate" ? "neutral" : "orange"}
                  decorative
                />
                <span className="wf-outcome-destination">{specialName}</span>
              </>
            ) : (
              (specialName ?? (missing ? "Step removed" : undefined))
            )}
          </SelectValue>
        </SelectTrigger>
        <SelectContent
          data-outcome-choices=""
          align="end"
          onKeyDown={(event) => {
            if (event.key === "Escape") event.stopPropagation();
          }}
        >
          {missing && (
            <SelectItem value={key} disabled>
              Step removed
            </SelectItem>
          )}
          {destinations.map((step) => (
            <SelectItem key={step.key} value={`step:${step.id}`}>
              <ColorIcon item={step} />
              <span className="wf-outcome-destination">{step.name}</span>
            </SelectItem>
          ))}
          <SelectSeparator />
          {specialTargets.map(({ value, name, hint }) => (
            <SelectItem key={value} value={value} aria-label={name}>
              <span>{name}</span>
              <small className="flow-panel-note">{hint}</small>
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    );
  };

  // A template's rows: the name, whether it leads on or back, and where.
  if (auto) {
    const here = steps.findIndex((step) => step.id === item.id);
    return (
      <section className="flow-panel-section" aria-labelledby={heading}>
        <span id={heading}>Outcomes</span>
        {outcomes.length > 0 && (
          <ul className="wfl-outs">
            {outcomes.map((outcome, index) => {
              const to = outcome.to.kind === "step" ? outcome.to.id : undefined;
              const back =
                to !== undefined &&
                to !== "" &&
                steps.findIndex((step) => step.id === to) < here;
              return (
                <li className="wfl-out" key={outcome.id}>
                  <span className="wfl-out-name">
                    {nameBox(outcome, index + 1)}
                  </span>
                  <span className="wfl-out-arrow">
                    <DesktopIcon
                      name={back ? "CornerUpLeft" : "ArrowRight"}
                      size={14}
                    />
                  </span>
                  {destinationSelect(outcome, index + 1)}
                  <span className="wfl-out-remove">
                    <Button
                      variant="ghost"
                      size="icon-compact"
                      aria-label={`Remove outcome ${index + 1}`}
                      onClick={() =>
                        replace(outcomes.filter(({ id }) => id !== outcome.id))
                      }
                    >
                      <DesktopIcon name="X" size={12} />
                    </Button>
                  </span>
                </li>
              );
            })}
          </ul>
        )}
        <span className="tpl-add">{addButton}</span>
      </section>
    );
  }

  return (
    <section
      className="flow-panel-section wf-outcomes"
      aria-labelledby={heading}
    >
      <h3 id={heading}>Outcomes</h3>
      {outcomes.length > 0 && (
        <ol className="wf-outcome-rows">
          {outcomes.map((outcome, index) => {
            const number = index + 1;
            const key = targetKey(outcome.to);
            const here = steps.findIndex((step) => step.id === item.id);
            const there = steps.findIndex((step) => `step:${step.id}` === key);
            const back = there >= 0 && there < here;
            const missing =
              key.startsWith("step:") &&
              key !== "step:" &&
              !destinations.some(({ id }) => key === `step:${id}`);
            return (
              <li className="wf-outcome-row" key={outcome.id}>
                <Tooltip
                  content={<span>{outcome.name}</span>}
                  disabled={!outcome.name}
                  overflowOnly
                >
                  {nameBox(outcome, number)}
                </Tooltip>
                <span className="wf-outcome-arrow text-muted-foreground">
                  <DesktopIcon
                    name={back ? "CornerUpLeft" : "ArrowRight"}
                    size={14}
                  />
                </span>
                {destinationSelect(outcome, number)}
                {missing && (
                  <p className="flow-panel-note">
                    The destination was removed. Choose a current step to change
                    it.
                  </p>
                )}
                <DropdownMenu>
                  <DropdownMenuTrigger asChild>
                    <Button
                      variant="ghost"
                      size="icon-compact"
                      aria-label={`Outcome ${number} actions`}
                      disabled={busy}
                    >
                      <DesktopIcon name="Ellipsis" />
                    </Button>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end">
                    <DropdownMenuItem
                      disabled={index === 0}
                      onSelect={() =>
                        replace(moved(outcomes, index, index - 1))
                      }
                    >
                      Move up
                    </DropdownMenuItem>
                    <DropdownMenuItem
                      disabled={number === outcomes.length}
                      onSelect={() =>
                        replace(moved(outcomes, index, index + 1))
                      }
                    >
                      Move down
                    </DropdownMenuItem>
                    <DropdownMenuItem
                      onSelect={() =>
                        replace(outcomes.filter(({ id }) => id !== outcome.id))
                      }
                    >
                      Remove outcome
                    </DropdownMenuItem>
                  </DropdownMenuContent>
                </DropdownMenu>
              </li>
            );
          })}
        </ol>
      )}
      {addButton}
      <label className="flow-panel-section wf-switch">
        <span>Only move where its outcomes lead</span>
        <Switch
          size="compact"
          checked={only}
          aria-label="Only move where its outcomes lead"
          disabled={busy}
          onCheckedChange={(enabled) =>
            change({ ...draft, outcomes, only_outcomes: enabled })
          }
        />
        <small>Canceled and Duplicate stay possible.</small>
      </label>
      {asksShown && (
        <label className="flow-panel-section wf-switch">
          <span>Always ask me, also in a Plan</span>
          <Switch
            size="compact"
            checked={asks}
            aria-label="Always ask me, also in a Plan"
            disabled={busy}
            onCheckedChange={(enabled) =>
              change({
                outcomes,
                only_outcomes: only,
                always_asks: enabled,
              })
            }
          />
          <small>A passed check does not skip this review.</small>
        </label>
      )}
      {changed && !auto && (
        <>
          {!valid && (
            <p className="flow-panel-note">
              Give each outcome a different name and choose where it leads.
            </p>
          )}
          <div className="flow-panel-section wf-panel-foot">
            <Button
              variant="ghost"
              size="sm"
              disabled={busy}
              onClick={() => setDraft(undefined)}
            >
              Cancel
            </Button>
            <Button
              size="sm"
              busy={busy}
              disabled={busy || !valid}
              onClick={() =>
                save(
                  {
                    outcomes: outcomes.map((outcome) => ({
                      ...outcome,
                      name: outcome.name.trim(),
                    })),
                    only_outcomes: only,
                    ...(asks !== Boolean(item.always_asks) && {
                      always_asks: asks,
                    }),
                  },
                  () => setDraft(undefined),
                )
              }
            >
              Save outcomes
            </Button>
          </div>
        </>
      )}
    </section>
  );
}

export function StepOutcomeList({
  item,
  steps,
}: {
  item: Step & OutcomeStepEntries;
  steps: readonly Step[];
}) {
  if (!item.outcomes?.length) return null;
  return (
    <ul className="wf-outcome-summary">
      {item.outcomes.map(({ id, name, to }) => (
        <li key={id}>
          <span>{name}</span>
          <DesktopIcon name="ArrowRight" size={14} />
          <span>
            {to.kind === "step"
              ? (steps.find((step) => step.id === to.id)?.name ??
                "Step removed")
              : specialTargets.find(({ value }) => value === to.kind)?.name}
          </span>
        </li>
      ))}
    </ul>
  );
}
