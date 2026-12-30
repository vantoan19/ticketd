import type { ChatStatus } from "@/features/chats/client";

/** Waits for the person: approval, question, a block, or a failure not yet seen. */
export const needsYou = (status: ChatStatus) =>
  status.rank === "approval" ||
  status.rank === "question" ||
  status.rank === "blocked" ||
  status.rank === "failed";
