/** What goes on at the step of a ticket, and the person's Start of its Agent. */
import { g } from "@/lib/wire-guard";
import { invoke } from "./bridge-failure";
import { lazySchema } from "./lazy-schema";
import type { StartStep } from "./bindings/StartStep";
import type { StepAutomation as WireStepAutomation } from "./bindings/StepAutomation";
import type { StepStarted as WireStepStarted } from "./bindings/StepStarted";
import type { StepState as WireStepState } from "./bindings/StepState";
import type { ValidatedWire } from "./validated-wire";

export type { StartStep };

const reasonSchema = lazySchema(() =>
  g.discriminatedUnion("kind", [
    g.object({ kind: g.literal("you_start") }),
    g.object({ kind: g.literal("you_stopped") }),
    g.object({ kind: g.literal("folder_missing") }),
    g.object({
      kind: g.literal("work_missing"),
      ticket: g.string(),
      computer: g.string().optional(),
    }),
    g.object({
      kind: g.literal("work_clashes"),
      tickets: g.array(g.string()),
    }),
    g.object({ kind: g.literal("agent_gone") }),
    g.object({ kind: g.literal("own_work") }),
    g.object({ kind: g.literal("outdated") }),
    g.object({ kind: g.literal("app_missing"), app: g.string() }),
    g.object({ kind: g.literal("off_here") }),
    g.object({ kind: g.literal("moved_twice") }),
    g.object({ kind: g.literal("too_often") }),
    g.object({ kind: g.literal("made_by_agent") }),
    g.object({ kind: g.literal("trashed") }),
    g.object({ kind: g.literal("project_archived") }),
    g.object({ kind: g.literal("folder_held"), chats: g.array(g.string()) }),
    g.object({
      kind: g.literal("blocker_ended"),
      tickets: g.array(g.string()),
    }),
    g.object({ kind: g.literal("nothing_blocks") }),
    g.object({ kind: g.literal("no_way_on") }),
  ]),
);

const standingSchema = lazySchema(() =>
  g.discriminatedUnion("kind", [
    g.object({ kind: g.literal("open") }),
    g.object({
      kind: g.literal("working"),
      since: g.string(),
      driven: g.boolean(),
    }),
    g.object({
      kind: g.literal("in_line"),
      behind: g.enum(["undo", "places", "blockers", "agent_at_work", "folder"]),
      holders: g.array(g.string()).optional(),
    }),
    g.object({
      kind: g.literal("working_elsewhere"),
      computer: g.string(),
      since: g.string(),
      no_news: g.boolean().optional(),
    }),
    g.object({ kind: g.literal("waits"), reason: reasonSchema }),
    g.object({
      kind: g.literal("stopped"),
      text: g.string(),
      reason: reasonSchema.optional(),
    }),
  ]),
);

export const stepStateSchema = lazySchema(() =>
  g.object({
    reference: g.string(),
    visit: g.string(),
    agent: g.string().nullable(),
    run: g.string().nullable(),
    chat_id: g.string().nullable(),
    unchecked: g.boolean().optional(),
    standing: standingSchema,
    check: g.boolean(),
    own_work: g.array(g.string()),
  }),
);
export type StepState = ValidatedWire<typeof stepStateSchema, WireStepState>;
export type Standing = StepState["standing"];

const stepStartedSchema = lazySchema(() =>
  g.discriminatedUnion("kind", [
    g.object({
      kind: g.literal("runs"),
      run: g.string(),
      chat_id: g.string().optional(),
    }),
    g.object({
      kind: g.literal("yours_to_drive"),
      agent: g.string(),
      chat_id: g.string().optional(),
    }),
  ]),
);
export type StepStarted = ValidatedWire<
  typeof stepStartedSchema,
  WireStepStarted
>;

const stepAutomationSchema = lazySchema(() =>
  g.object({
    step_id: g.string(),
    step: g.string(),
    workflow_id: g.string(),
    workflow: g.string(),
    agent: g.string(),
    access: g.enum(["read", "check", "edit"]),
    on: g.boolean(),
    others: g.array(g.object({ id: g.string(), name: g.string() })),
  }),
);
export type StepAutomation = ValidatedWire<
  typeof stepAutomationSchema,
  WireStepAutomation
>;

export const stepsClient = {
  /** The steps set to start their Agent by itself, and whether they do here. */
  async automations(): Promise<StepAutomation[]> {
    return g
      .array(stepAutomationSchema)
      .parse(await invoke("step_automations"));
  },
  /** On or off on this computer, for the Agent and access each step has now. */
  async switch(steps: string[], on: boolean): Promise<void> {
    await invoke("switch_steps", { steps, on });
  },
  /** A ticket with no visit or place is left out. */
  async states(references: string[]): Promise<StepState[]> {
    return g
      .array(stepStateSchema)
      .parse(await invoke("step_states", { references }));
  },
  async start(requestId: string, start: StartStep): Promise<StepStarted> {
    return stepStartedSchema.parse(
      await invoke("start_step", { requestId, start }),
    );
  },
  /** The ticket goes back to its check, which starts again. */
  async checkAgain(requestId: string, start: StartStep): Promise<StepStarted> {
    return stepStartedSchema.parse(
      await invoke("check_again", { requestId, start }),
    );
  },
};
