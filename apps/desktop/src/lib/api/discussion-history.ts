import { z } from "zod";
import { invoke } from "@/lib/api/bridge-failure";
import { lazySchema } from "@/lib/api/lazy-schema";
import type { DiscussionHistory as WireHistory } from "./bindings/DiscussionHistory";
import type { ValidatedWire } from "./validated-wire";

const historySchema = lazySchema(() =>
  z.enum(["no_agent", "here", "not_on_this_computer", "restored"]),
);

export type DiscussionHistory = ValidatedWire<
  typeof historySchema,
  WireHistory
>;

/** Whether this computer holds the Chat behind a discussion's Agent replies. */
export const discussionHistory = async (discussionId: string) =>
  historySchema.parse(await invoke("discussion_history", { discussionId }));
