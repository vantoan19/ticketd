import { attachments } from "@/lib/api/attachments";
import { client, type Ticket } from "@/lib/api/client";
import { toFailure } from "@/lib/api/bridge-failure";
import {
  ticketTagGroupsClient,
  type TicketTagVocabulary,
} from "@/lib/api/ticket-tag-groups";
import { read } from "./catalog";

// The catalogue: reads that more than one part of the desktop shares, declared
// once. A view uses them through a domain module, never by naming the client.

/**
 * One Ticket by reference; null when the core says it does not exist. "Gone" is
 * an answer, not a failure, so it is cached and shared like a Ticket: a later
 * read that fails another way keeps it. A Ticket returned by a write fills it.
 */
export const ticketRead = read({
  key: "ticket",
  call: async (reference: string): Promise<Ticket | null> => {
    try {
      return await client.showTicket(reference);
    } catch (reason) {
      if (toFailure(reason).code === "not_found") return null;
      throw reason;
    }
  },
  failure: (reference) => `load ${reference}`,
  seededBy: { ticket: (value) => ({ args: value.reference, value }) },
});

export const ticketTagVocabularyRead = read<null, TicketTagVocabulary>({
  key: "ticket-tag-vocabulary",
  call: ticketTagGroupsClient.read,
  failure: "load workspace tags",
});

/** Which Workspace the page's Files belong to. Only a replaced Workspace changes it. */
export const attachmentWorkspaceRead = read<null, string>({
  key: "attachment-workspace",
  call: () => attachments.workspaceId(),
  failure: "load the preview",
});

/** An absent File link is a successful answer. A failed read keeps its last File. */
export const attachmentLinkRead = read({
  key: "attachment-link",
  call: async (uri: string) => {
    try {
      return await attachments.resolve(uri);
    } catch (reason) {
      if (toFailure(reason).code === "not_found") return null;
      throw reason;
    }
  },
  failure: "find the linked file",
});
