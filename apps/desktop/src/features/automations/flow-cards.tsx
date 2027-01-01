import type { HarnessInfo } from "@/features/chats/client";
import type { FC, ReactNode } from "react";
import { Badge } from "@/components/ui/badge";
import {
  DesktopIcon,
  type DesktopIconName,
} from "@/components/ui/desktop-icon";
import {
  folderName,
  projectName,
  scheduleText,
  statusText,
  typeText,
  textInWords,
} from "@/features/automations/automation-text";
import { TRIGGER_ID } from "@/features/automations/canvas-layout";
import {
  type AutomationAgent,
  type AutomationCheck,
  type AutomationDefinition,
  type AutomationStep,
  type AutomationTrigger,
} from "@/features/automations/client";
import type { WorkflowSetup } from "@/lib/api/ticket-types";
import type { Project, ProjectStatusColumn } from "@/lib/api/client";

/* What the cards of a flow say, for the editor and for a run alike. */

export const TRIGGER_KINDS: Record<AutomationTrigger["kind"], string> = {
  ticket_created: "When a ticket is created",
  ticket_updated: "When a ticket is updated",
  status_changed: "When the status changes",
  ticket_type_changed: "When the ticket type changes",
  tag_added: "When a tag is added",
  tag_removed: "When a tag is removed",
  activity_created: "When an update is posted",
  agent_assigned: "When an Agent is assigned",
  schedule: "On a schedule",
  by_hand: "By hand",
};
const STEP_KINDS: Record<AutomationStep["kind"], string> = {
  run_agent: "Run agent",
  change_ticket: "Change ticket",
  notify: "Notify me",
  if: "If",
};

export type Card = {
  id: string;
  /** The small line above: what kind of card this is. */
  kind: string;
  /** What it does, in words; with `kind`, its accessible name. */
  title: string;
  /** The title as shown, when it is more than the words. */
  shown?: ReactNode;
  detail?: string;
  icon:
    | "trigger"
    | "tag"
    | "schedule"
    | "hand"
    | "agent"
    | "change"
    | "notify"
    | "if";
  /**
   * The two lines of a status trigger, which read on from one to the other:
   * "Status changes to" / "In review", or "From In progress" / "To In review".
   */
  words?: { kind: string; title: string };
  /** Nothing chosen yet: the card is a prompt. */
  unset: boolean;
  /** Which menu the card carries. */
  menu: "choose-trigger" | "change-trigger" | "step";
};

/**
 * `only` is the line its conditions add (see `conditionsLine`); `projects` names a
 * Project status, where the list is at hand.
 */
export type CardNames = {
  workflow?: WorkflowSetup | undefined;
  deletedStatuses?: Readonly<Record<string, string>> | undefined;
};

export function triggerCard(
  trigger: AutomationDefinition["trigger"],
  only?: string,
  projects?: Project[],
  workspaceStatuses?: readonly ProjectStatusColumn[],
  names?: CardNames,
): Card {
  if (!trigger)
    return {
      id: TRIGGER_ID,
      kind: "Trigger",
      title: "Choose what starts it",
      icon: "trigger",
      unset: true,
      menu: "choose-trigger",
    };
  const kind = TRIGGER_KINDS[trigger.kind];
  const detail = only ? { detail: only } : {};
  if (trigger.kind === "status_changed") {
    const to =
      trigger.to &&
      statusText(
        trigger.to,
        trigger.to_project_status,
        projects,
        workspaceStatuses,
        names?.deletedStatuses,
      );
    const from =
      trigger.from &&
      statusText(
        trigger.from,
        trigger.from_project_status,
        projects,
        workspaceStatuses,
        names?.deletedStatuses,
      );
    return {
      id: TRIGGER_ID,
      kind,
      title: !to
        ? "Choose a status"
        : from
          ? `From ${from} to ${to}`
          : `To ${to}`,
      ...(to && {
        words: from
          ? { kind: `From ${from}`, title: `To ${to}` }
          : { kind: "Status changes to", title: to },
      }),
      ...detail,
      icon: "trigger",
      unset: !to,
      menu: "change-trigger",
    };
  }
  if (trigger.kind === "ticket_type_changed") {
    const to = typeText(trigger.to, names?.workflow);
    return {
      id: TRIGGER_ID,
      kind,
      title: trigger.to ? `To ${to}` : to,
      words: { kind: "Ticket type changes to", title: to },
      ...detail,
      icon: "trigger",
      unset: !trigger.to,
      menu: "change-trigger",
    };
  }
  // Nothing narrows these two: a condition is about a ticket.
  if (trigger.kind === "schedule") {
    const { schedule } = trigger;
    return {
      id: TRIGGER_ID,
      kind,
      title: scheduleText(schedule),
      icon: "schedule",
      unset:
        schedule.kind === "every_hours"
          ? schedule.hours < 1
          : schedule.weekdays.length === 0 || !schedule.time,
      menu: "change-trigger",
    };
  }
  if (trigger.kind === "by_hand")
    return {
      id: TRIGGER_ID,
      kind,
      title: "When you run it",
      icon: "hand",
      unset: false,
      menu: "change-trigger",
    };
  if (trigger.kind !== "tag_added" && trigger.kind !== "tag_removed")
    return {
      id: TRIGGER_ID,
      kind: "Trigger",
      title: kind,
      ...detail,
      icon: "trigger",
      unset: false,
      menu: "change-trigger",
    };
  const tag = trigger.tag.trim();
  return {
    id: TRIGGER_ID,
    kind,
    ...detail,
    title: tag || "Choose a tag",
    ...(tag && {
      shown: (
        <Badge variant="tag" size="sm">
          {tag}
        </Badge>
      ),
    }),
    icon: "tag",
    unset: !tag,
    menu: "change-trigger",
  };
}

/** `projects` names the project an If checks for, where the list is at hand. */
export function stepCard(
  step: AutomationStep,
  agents: AutomationAgent[],
  projects?: Project[],
  catalog?: readonly HarnessInfo[],
  workspaceStatuses?: readonly ProjectStatusColumn[],
  names?: CardNames,
): Card {
  const kind = STEP_KINDS[step.kind];
  if (step.kind === "change_ticket") {
    const change = step.change;
    // Named by its action as soon as one is chosen, as the panel shows it; the
    // card's "Needs" line says what is still missing.
    const [title, finished] =
      change?.action === "add_tag"
        ? change.tag.trim()
          ? [`Add tag ${change.tag.trim()}`, true]
          : ["Add a tag", false]
        : change?.action === "remove_tag"
          ? change.tag.trim()
            ? [`Remove tag ${change.tag.trim()}`, true]
            : ["Remove a tag", false]
          : change?.action === "set_status"
            ? [
                `Set status to ${statusText(change.status, change.project_status, projects, workspaceStatuses, names?.deletedStatuses)}`,
                true,
              ]
            : change?.action === "set_ticket_type"
              ? [
                  change.ticket_type
                    ? `Set ticket type to ${typeText(change.ticket_type, names?.workflow)}`
                    : "Set the ticket type",
                  Boolean(change.ticket_type),
                ]
              : change?.action === "post_update"
                ? ["Post an update", change.text.trim() !== ""]
                : ["Choose a change", false];
    const detail =
      change?.action === "post_update" ? textInWords(change.text) : "";
    const deleted =
      change?.action === "set_status" &&
      change.project_status &&
      names?.deletedStatuses &&
      Object.hasOwn(names.deletedStatuses, change.project_status)
        ? names.deletedStatuses[change.project_status]
        : undefined;
    return {
      id: step.id,
      kind,
      title,
      ...(deleted && {
        words: { kind: "Set status to", title: `${deleted}, deleted` },
      }),
      ...(detail && { detail }),
      icon: "change",
      unset: !finished,
      menu: "step",
    };
  }
  if (step.kind === "notify") {
    const message = textInWords(step.text);
    return {
      id: step.id,
      kind,
      title: message || "Write a message",
      detail: step.opens === "run" ? "Opens the run" : "Opens the ticket",
      icon: "notify",
      unset: !message,
      menu: "step",
    };
  }
  if (step.kind === "if") {
    const asked = ifTitle(step.checks, projects, workspaceStatuses, names);
    const only = step.checks.length === 1 ? step.checks[0] : undefined;
    const deleted =
      only?.kind === "status" &&
      only.project_status &&
      names?.deletedStatuses &&
      Object.hasOwn(names.deletedStatuses, only.project_status)
        ? names.deletedStatuses[only.project_status]
        : undefined;
    return {
      id: step.id,
      kind,
      title: asked || "Choose what to check",
      ...(deleted &&
        only?.kind === "status" && {
          words: {
            kind: `If status ${only.is ? "is" : "is not"}`,
            title: `${deleted}, deleted`,
          },
        }),
      icon: "if",
      unset: !asked,
      menu: "step",
    };
  }
  const agent = agents.find((item) => item.id === step.agent_id);
  const where = step.execution_folder
    ? `in ${folderName(step.execution_folder)}`
    : null;
  return {
    id: step.id,
    kind,
    title: agent ? agent.name.trim() || "New agent" : "Choose an agent",
    ...(agent && {
      detail: [catalog?.find((item) => item.id === agent.harness)?.name, where]
        .filter(Boolean)
        .join(" · "),
    }),
    icon: "agent",
    unset: !agent,
    menu: "step",
  };
}

/**
 * One check in words: "has tag verified", "status is not Done". A check with
 * nothing chosen yet says nothing.
 */
export function checkWords(
  check: AutomationCheck,
  projects?: Project[],
  workspaceStatuses?: readonly ProjectStatusColumn[],
  names?: CardNames,
): string {
  if (check.kind === "tag")
    return check.tag.trim()
      ? `${check.has ? "has" : "does not have"} tag ${check.tag.trim()}`
      : "";
  if (check.kind === "status")
    return check.status
      ? `status ${check.is ? "is" : "is not"} ${statusText(check.status, check.project_status, projects, workspaceStatuses, names?.deletedStatuses)}`
      : "";
  if (check.kind === "ticket_type")
    return check.ticket_type
      ? `type ${check.is ? "is" : "is not"} ${typeText(check.ticket_type, names?.workflow)}`
      : "";
  if (check.project_id === undefined) return "";
  if (check.project_id === null)
    return check.is ? "has no project" : "has a project";
  // A run shows the Automation as it was, without the list of projects.
  const name = projects
    ? projectName(check.project_id, projects)
    : "the one chosen";
  return `project ${check.is ? "is" : "is not"} ${name}`;
}

/** What an If asks of the ticket, in words; nothing until a check says something. */
function ifTitle(
  checks: AutomationCheck[],
  projects?: Project[],
  workspaceStatuses?: readonly ProjectStatusColumn[],
  names?: CardNames,
): string {
  const words = checks
    .map((check) => checkWords(check, projects, workspaceStatuses, names))
    .filter(Boolean);
  return words.length > 0 ? `Ticket ${words.join(" and ")}` : "";
}

/** What each line that is not simply the next step says. */
export const PATH_LABELS = { yes: "Yes", no: "No", failure: "If it fails" };
/** The pill a path's label sits in, for React Flow's edge label. */
export const PATH_LABEL_SHAPE = {
  labelBgPadding: [6, 3] as [number, number],
  labelBgBorderRadius: 4,
};

export const cardName = (card: Card) => `${card.kind}: ${card.title}`;
/** The two lines a card shows. */
export const cardWords = ({
  kind,
  title,
  shown,
  words,
}: Card): { kind: string; title: ReactNode } =>
  words ?? { kind, title: shown ?? title };
/**
 * What a click or Enter on a card does: opens its panel, which takes focus as
 * it opens. A panel that is already open is given focus again.
 */
export function openCard(
  id: string,
  selected: boolean,
  onSelect: (id: string) => void,
) {
  onSelect(id);
  if (selected) document.querySelector<HTMLElement>(".flow-panel")?.focus();
}
/** A card's button on the canvas, by the card's id. */
export const cardElement = (id: string) =>
  [...document.querySelectorAll<HTMLElement>("[data-flow-card]")].find(
    (card) => card.dataset.flowCard === id,
  ) ?? null;
/** Moves focus to a card on the canvas, as when its panel closes. */
export const focusCard = (id: string) => cardElement(id)?.focus();
/** The kind a card is colored by: every trigger alike, each step by its own. */
export const cardColor = (card: Card) =>
  card.menu === "step" ? card.icon : "trigger";
/** One of the drawn icons, sized by the place it sits in. */
function drawn(name: DesktopIconName) {
  const CardIcon: FC<{ size?: number; "aria-hidden"?: boolean }> = () => (
    <DesktopIcon name={name} size="inherit" />
  );
  return CardIcon;
}

/** The icon a card leads with. */
export const CARD_ICONS = {
  trigger: drawn("Zap"),
  schedule: drawn("CalendarClock"),
  hand: drawn("Play"),
  tag: drawn("Tag"),
  agent: drawn("Bot"),
  change: drawn("SquarePen"),
  notify: drawn("Bell"),
  if: drawn("Split"),
};
