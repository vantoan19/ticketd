import type { InstructionTopic } from "@/features/documents/api";

export const topicCopy = {
  tickets: {
    label: "Tickets",
    when: "When agents create or change a ticket",
    before: "ticket work",
  },
  updates: {
    label: "Updates",
    when: "When agents post an update to a ticket’s Activity",
    before: "posting an update",
  },
  documents: {
    label: "Documents",
    when: "When agents write a Document",
    before: "writing a Document",
  },
  files: {
    label: "Files",
    when: "When agents attach files to tickets or Documents",
    before: "attaching files",
  },
  evidence: {
    label: "Evidence",
    when: "When agents record branches, pull requests and checks",
    before: "recording evidence",
  },
  plans: {
    label: "Plans",
    when: "When agents break work into a Plan",
    before: "planning",
  },
  today: {
    label: "Today",
    when: "When agents help you plan your day",
    before: "working on Today",
  },
  whiteboards: {
    label: "Whiteboards",
    when: "When agents read or change Whiteboards",
    before: "working on a Whiteboard",
  },
} satisfies Record<
  InstructionTopic,
  { label: string; when: string; before: string }
>;
