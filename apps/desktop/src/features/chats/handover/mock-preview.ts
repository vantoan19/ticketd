import type { ChatState } from "@/features/chats/client";
import { ChatError } from "@/features/chats/client";
import {
  type BriefEdit,
  handoverPreviewSchema,
  type HandoverPreview,
  type HandoverPreviewSection,
  type HandoverSent,
} from "@/features/chats/handover/commands";
import type { HandoverParty } from "@/features/chats/handover/party";

// Invented, like everything in the mock.
const section = (
  id: string,
  group: HandoverPreviewSection["group"],
  title: string,
  body: string,
  extra: Partial<HandoverPreviewSection> = {},
): HandoverPreviewSection => ({
  id,
  group,
  kind: group,
  title,
  body,
  caution: false,
  changed: false,
  removable: group !== "always",
  editable: group === "chat",
  ...extra,
});

const EXCERPTS = [
  section(
    "message:request",
    "chat",
    "Your request",
    "Make the sync retry safe.",
    { at: "2027-01-01T09:00:00Z", source: { message: "mock-request" } },
  ),
  section(
    "message:answer",
    "chat",
    "Builder’s answer",
    "The retry now waits for the first write to settle.",
    {
      author: "Builder",
      at: "2027-01-01T09:05:00Z",
      source: { message: "mock-answer" },
    },
  ),
];
const EARLIER = section(
  "message:earlier",
  "chat",
  "Builder’s answer",
  "The first write now records its key.",
  { author: "Builder", at: "2027-01-01T08:40:00Z" },
);

const LIMIT = 8000;

/** Replays the person's changes to the excerpts, as core does. */
function edited(edits: readonly BriefEdit[]) {
  const all = [...EXCERPTS, EARLIER];
  const state = new Map(
    all.map((one) => [one.id, { text: one.body, sent: one.id !== EARLIER.id }]),
  );
  for (const edit of edits) {
    const one = state.get(edit.id);
    const original = all.find((each) => each.id === edit.id);
    if (!one || !original)
      throw new ChatError(
        "failed",
        "that excerpt is no longer part of the handoff",
      );
    if (edit.action === "text") one.text = edit.text;
    else if (edit.action === "undo") {
      one.text = original.body;
      one.sent = original.id !== EARLIER.id;
    } else one.sent = edit.action === "include";
  }
  return all.map((one) => {
    const { text, sent } = state.get(one.id)!;
    const changed = text !== one.body;
    return {
      sent,
      section: {
        ...one,
        body: text,
        changed,
        ...(changed && { original: one.body }),
      },
    };
  });
}

export function mockPreview(
  chat: ChatState,
  to: HandoverParty,
  edits: readonly BriefEdit[],
): HandoverPreview {
  const excerpts = edited(edits);
  const records = chat.links.map((link) =>
    section(
      `record:${link.id}`,
      "record",
      "reference" in link && link.reference ? link.reference : link.title,
      link.title,
    ),
  );
  const always = [
    ...(to.agent
      ? [
          section(
            "role",
            "always",
            `${to.agent.name}’s instructions`,
            "Reads changes and reports problems.",
          ),
        ]
      : []),
    section("guide", "always", "Workflow guide", "Write a test for every fix."),
  ];
  const sent = excerpts.filter((one) => one.sent).map((one) => one.section);
  const used = sent.reduce((sum, one) => sum + one.body.length, 0);
  const over = Math.max(0, used - LIMIT);
  return handoverPreviewSchema.parse({
    to,
    sections: [...sent, ...records, ...always],
    left_out: excerpts
      .filter((one) => !one.sent)
      .map((one) => ({ section: one.section, why: "earlier" })),
    more_left_out: false,
    room: { limit: LIMIT, used, over },
    over,
    returning: false,
    notes: [],
    access: {
      folder: chat.folder
        ? { path: chat.folder.path, worktree: null, available: true }
        : null,
      records: chat.links.map((link) => ({
        kind: link.kind,
        id: link.id,
        reference: "reference" in link ? (link.reference ?? null) : null,
        title: link.title,
      })),
      terminals: [],
      services: [],
      unknown: [],
    },
  });
}

/** The list under a sent message: what was in the preview and not left out. */
export function mockSent(
  preview: HandoverPreview,
  leftOut: readonly string[],
): HandoverSent["sections"] {
  const sent = preview.sections.filter((one) => !leftOut.includes(one.id));
  const records = sent.filter((one) => one.group === "record");
  return [
    ...sent
      .filter((one) => one.group === "chat")
      .map(({ id, title, body }) => ({ id, label: title, text: body })),
    ...(records.length
      ? [
          {
            id: "records",
            label: "Linked records",
            text: records.map((one) => one.title).join(", "),
          },
        ]
      : []),
    ...sent
      .filter((one) => one.group === "always")
      .map(({ id, title, body }) => ({ id, label: title, text: body })),
  ];
}
