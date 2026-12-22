import { invoke as tauriInvoke, type InvokeArgs } from "@tauri-apps/api/core";
import { z } from "zod";
import { automationDefinitionSchema } from "@/features/automations/client";
import type { BridgeCommand } from "@/lib/api/bridge-commands";

const invoke: <T>(command: BridgeCommand, args?: InvokeArgs) => Promise<T> =
  tauriInvoke;

const profileSchema = z.object({
  name: z.string().nullish(),
  handle: z.string().nullish(),
  avatar: z.string().nullish(),
  description: z.string().nullish(),
  instructions: z.string().nullish(),
  preferences: z.string().nullish(),
  runs_with: z
    .object({ harness: z.string(), model: z.string().nullable() })
    .nullish(),
});
export type ProfileChanges = z.infer<typeof profileSchema>;

const changeSchema = z.discriminatedUnion("kind", [
  z.object({
    kind: z.literal("agent"),
    agent_id: z.string().nullable(),
    changes: profileSchema,
  }),
  z.object({
    kind: z.literal("automation"),
    automation_id: z.string().nullable(),
    definition: automationDefinitionSchema,
  }),
]);
export type ProposedChange = z.infer<typeof changeSchema>;

const proposalSchema = z.object({
  id: z.string(),
  change: changeSchema,
  note: z.string(),
  proposed_by: z.string().nullable(),
  state: z.enum(["pending", "accepted", "declined"]),
  created_at: z.string(),
});
export type Proposal = z.infer<typeof proposalSchema>;

const reviewSchema = z.object({
  proposal: proposalSchema,
  current: changeSchema.nullable(),
  automations: z.array(
    z.object({ id: z.string(), name: z.string(), enabled: z.boolean() }),
  ),
  switches_off: z.boolean(),
  changed_since: z.boolean(),
  seen: z.string(),
});
export type ProposalReview = z.infer<typeof reviewSchema>;

const appliedSchema = z.object({
  target_id: z.string(),
  unattended_kept: z.string().nullable(),
});
export type AppliedChange = z.infer<typeof appliedSchema>;

const revisionSchema = z.object({
  id: z.string(),
  configuration: changeSchema,
  cause: z.enum(["edit", "automation_editor", "proposal", "restore"]),
  replaced_at: z.string(),
});
export type Revision = z.infer<typeof revisionSchema>;

export const proposalsClient = {
  /** Those waiting for a decision, newest first. */
  async list(): Promise<Proposal[]> {
    return z.array(proposalSchema).parse(await invoke("proposal_list"));
  },
  async review(id: string): Promise<ProposalReview> {
    return reviewSchema.parse(await invoke("proposal_review", { id }));
  },
  async accept(id: string, seen: string): Promise<AppliedChange> {
    return appliedSchema.parse(await invoke("proposal_accept", { id, seen }));
  },
  async decline(id: string): Promise<void> {
    await invoke("proposal_decline", { id });
  },
  async revisions(targetId: string): Promise<Revision[]> {
    return z
      .array(revisionSchema)
      .parse(await invoke("revision_list", { targetId }));
  },
  async restore(id: string): Promise<AppliedChange> {
    return appliedSchema.parse(await invoke("revision_restore", { id }));
  },
};
