import { g, type Infer } from "@/lib/wire-guard";
import type { TicketStatus } from "@/lib/statuses";
import { statusSchema } from "./client";
import { lazySchema } from "./lazy-schema";
import { colorSchema, type TicketTagColor } from "./ticket-tag-groups";
import { ticketTypeRefSchema } from "./ticket-type-ref";

export const NEEDS_INFO_STATUS_ID = "3e080ae5-dc6d-57cf-af73-01430aa6bbdb";
export const EVERYDAY_WORKFLOW_ID = "00000000-0000-4000-8000-000000000001";

const workflowIdentitySchema = g.object({ id: g.string(), name: g.string() });
export const statusChoiceSchema = lazySchema(() =>
  workflowIdentitySchema.extend({ kind: statusSchema, color: colorSchema }),
);
export const outcomeTargetSchema = g.union([
  g.object({ kind: g.literal("step"), id: g.string() }),
  g.object({ kind: g.literal("needs_info") }),
  g.object({ kind: g.literal("duplicate") }),
]);
export const outcomeSchema = g.object({
  id: g.string(),
  name: g.string(),
  to: outcomeTargetSchema,
});
export type OutcomeTarget = Infer<typeof outcomeTargetSchema>;
export type Outcome = Infer<typeof outcomeSchema>;
const stepAccessSchema = g.enum(["read", "check", "edit"]);
const stepWhoSchema = g.discriminatedUnion("kind", [
  g.object({ kind: g.literal("you") }),
  g.object({ kind: g.literal("holder") }),
  g.object({ kind: g.literal("nobody") }),
  g.object({
    kind: g.literal("agent"),
    agent: g.string(),
    starts: g.enum(["by_hand", "by_itself"]),
    access: stepAccessSchema,
    asks_for: stepAccessSchema.optional(),
  }),
]);

export type StepWho = Infer<typeof stepWhoSchema>;
export type StepOwnerEntries = {
  about?: string | undefined;
  who?: StepWho | undefined;
  says?: string | undefined;
};

export type OutcomeStepEntries = {
  outcomes?: Outcome[] | undefined;
  only_outcomes?: boolean | undefined;
  /** A review that asks you also in a Plan that is reviewed once. */
  always_asks?: boolean | undefined;
};

export const workflowStepSchema = lazySchema(() =>
  statusChoiceSchema.extend({
    default: g.boolean(),
    start: g.boolean(),
    who: stepWhoSchema.optional(),
    about: g.string().optional(),
    says: g.string().optional(),
    outcomes: g.array(outcomeSchema).optional(),
    only_outcomes: g.boolean().optional(),
    always_asks: g.boolean().optional(),
  }),
);
export const workflowSchema = lazySchema(() =>
  workflowIdentitySchema.extend({
    about: g.string(),
    project_id: g.string().nullable(),
    copy_of: g.string().nullable(),
    steps: g.array(workflowStepSchema),
  }),
);
export const resolvedWorkflowOutcomeSchema = lazySchema(() =>
  g.object({
    outcome: g.string(),
    name: g.string(),
    to: statusChoiceSchema,
    way: g.enum(["on", "back", "pause", "end"]),
    instead: g.boolean(),
  }),
);
export type ResolvedWorkflowOutcome = Infer<
  typeof resolvedWorkflowOutcomeSchema
>;
export const waySchema = lazySchema(() =>
  resolvedWorkflowOutcomeSchema.extend({ basis: g.string() }),
);
export type Way = Infer<typeof waySchema>;

export const ticketPlaceSchema = lazySchema(() =>
  g.object({
    workflow: workflowIdentitySchema,
    step: workflowStepSchema,
    ticket_type: ticketTypeRefSchema.nullable(),
    visit: g
      .object({
        id: g.string(),
        since: g.string(),
        came_with: g.enum(["type", "project"]).nullish(),
      })
      .nullish(),
    ways: g.array(waySchema).optional(),
    returns_to: statusChoiceSchema.nullish(),
    returns_instead: g.boolean().optional(),
    decision_basis: g.string().nullish(),
    last_decision: g
      .object({
        id: g.string(),
        activity_id: g.string().nullish(),
        name: g.string(),
        kind: g
          .enum([
            "change_requested",
            "answered",
            "paused",
            "accepted",
            "outcome",
          ])
          .nullish(),
        visit: g.string().nullish(),
      })
      .nullish(),
    check: g
      .object({
        step: g.string(),
        outcome: g.string(),
        passed: g.boolean(),
        agent_id: g.string().nullish(),
        agent: g.string().nullish(),
        revision: g.string().nullish(),
        activity_id: g.string().nullish(),
        outdated: g.boolean(),
        newer_revision: g.string().nullish(),
        newer_by: g.string().nullish(),
      })
      .nullish(),
  }),
);
export const mappingGroupSchema = lazySchema(() =>
  g.object({
    key: g.string(),
    source: statusChoiceSchema,
    workflow_id: g.string(),
    count: g.number().int().nonnegative(),
    suggested: statusChoiceSchema,
    choices: g.array(statusChoiceSchema),
  }),
);

export type Workflow = Infer<typeof workflowSchema>;
export type WorkflowStep = Infer<typeof workflowStepSchema>;
export type MappingGroup = Infer<typeof mappingGroupSchema>;
export type StatusMoves = Record<string, string>;

const projectTypeChoiceSchema = g.discriminatedUnion("kind", [
  g.object({ kind: g.literal("own") }),
  g.object({ kind: g.literal("workflow"), id: g.string() }),
]);

export const workflowFollowSchema = g.object({
  project_id: g.string().nullable(),
  ticket_type_id: g.string().nullable(),
  workflow_id: g.string(),
  choice: projectTypeChoiceSchema.nullable(),
});

export type ProjectTypeChoice = Infer<typeof projectTypeChoiceSchema>;
export type WorkflowFollow = Infer<typeof workflowFollowSchema>;

export type WorkflowStepEntries = {
  name?: string;
  kind?: TicketStatus;
  color?: TicketTagColor;
  default?: boolean;
  start?: boolean;
} & OutcomeStepEntries &
  StepOwnerEntries;

export type ProjectWorkflowEdit =
  | { kind: "rename"; name: string }
  | { kind: "save_step"; id?: string | null; entries: WorkflowStepEntries }
  | { kind: "delete_step"; id: string }
  | { kind: "order_steps"; steps: string[] };

export type WorkflowChange =
  | {
      kind: "save_workflow";
      id?: string | null;
      from?: string | null;
      name?: string;
      about?: string;
    }
  | { kind: "delete_workflow"; id: string; types_follow?: string | null }
  | { kind: "follow"; ticket_type: string; workflow: string | null }
  | {
      kind: "save_step";
      workflow: string;
      id?: string | null;
      entries: WorkflowStepEntries;
    }
  | { kind: "delete_step"; id: string }
  | { kind: "order_steps"; workflow: string; steps: string[] }
  | {
      kind: "follow_in_project";
      project: string;
      ticket_type: string;
      choice: ProjectTypeChoice | null;
    }
  | {
      kind: "copy_project_workflow";
      project: string;
      workflow: string;
      edits?: ProjectWorkflowEdit[];
    }
  | { kind: "restore_workspace_workflow"; project: string; workflow: string }
  | { kind: "use_workspace_workflows"; project: string };

export type MoveDestination = { kind: "type" | "project"; id: string | null };
export type TicketMoveRequest = {
  tickets: string[];
  to: MoveDestination;
  basis?: string;
  moves?: StatusMoves;
};
