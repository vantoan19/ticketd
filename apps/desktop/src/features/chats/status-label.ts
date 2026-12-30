import type { ChatStatus } from "@/features/chats/client";

/** The word naming a Chat's rank, for one-line summaries such as a ticket's Chats line. */
export const statusLabel = (status: ChatStatus) => status.label ?? status.word;
