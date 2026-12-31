import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect } from "storybook/test";
import { useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { PaneHeader } from "@/components/ui/list-header";
import { Textarea } from "@/components/ui/textarea";
import { ActivityDock } from "@/features/chats/ActivityDock";
import { DockSlot } from "@/features/chats/DockSlot";
import { chatState } from "@/features/chats/mock-client";
import type { PendingRequest } from "@/features/chats/model";
import { QuestionDrafts } from "@/features/chats/question-drafts";
import { InboxChat } from "./InboxChat";
const meta = {
  title: "Product Examples/Chats",
  component: InboxChat,
  args: { start: "chat", example: "question", answerMode: "immediate" },
  argTypes: {
    start: { control: false },
    answerMode: {
      control: "select",
      options: ["immediate", "pending", "fail once"],
    },
    example: {
      control: "select",
      options: [
        "question",
        "multiple questions",
        "choose several",
        "split approval",
        "described approval",
      ],
    },
  },
  tags: ["autodocs"],
  parameters: {
    layout: "padded",
    docs: {
      description: {
        component: [
          "Inspect a Chat opened from Inbox. The request title receives focus and the status reads Question. Use the arrow keys and Enter, or press the numbered shortcut from the request. Escape moves to Back to Inbox.",
          "After you choose an audience, the reply stays in the local example and the status changes to Working. The Inbox keeps only outstanding requests. Open the other Chat to try the same path from its row.",
          "Choose Multiple questions to answer in order, then use Back to edit an earlier answer. Use the Choose several example to toggle options and write a custom answer. The count includes the custom answer when the field contains text.",
          "Choose Split approval to see the one-time grant, the arrow for wider grants and the Deny button. Focus the request and press 2 to allow the session, or open the arrow and review the exact grant label first. Escape closes the menu and returns focus to the arrow.",
          "Choose Described approval for numbered rows that keep the grant scope visible beside the exact command and Copy action. Pick Pending or Fail once to inspect sending and retry states.",
          "This focused example uses the desktop request dock, WaitingCard header, Button, ButtonKeyHint and Textarea for questions, and DropdownMenu, IconButton and Tooltip for approvals. It sends no message to a provider.",
          "[Request dock source](https://github.com/vantoan19/ticketd/blob/main/apps/desktop/src/features/chats/ActivityDock.tsx) · [Start from Inbox](./?path=/story/product-examples-inbox--needs-you)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof InboxChat>;
export default meta;
export const WaitingForInput: StoryObj<typeof meta> = {
  render: (args) => (
    <InboxChat
      key={JSON.stringify([args.example, args.answerMode])}
      {...args}
    />
  ),
  play: async ({ canvas }) => {
    const pane = canvas.getByRole("region", { name: "Chat" });
    await expect(pane).toBeVisible();
    // jsdom has no layout. Measure the pane when the viewport has a width.
    if (pane.ownerDocument.documentElement.clientWidth > 0)
      await expect(pane.getBoundingClientRect().width).toBeGreaterThan(0);
  },
  tags: [
    "canonical",
    "manifest",
    "intent-chats",
    "intent-answer-chat",
    "intent-question",
    "intent-approval",
    "intent-wider-grant",
  ],
};

const releaseNotes = [
  "Check the [release notes](https://release-documentation.example.test/notes), [QA cases](https://quality-assurance.example.test/cases) and [customer notices](https://customer-communication.example.test/notices).",
  "[A relative link](../checklist) resolves at the destination.",
  "![Preview image](https://media.example.test/preview.png)",
  "<mark>Review before publishing.</mark>",
  "Check the hidden \u202e character.",
  "## Rollout",
  "Confirm the change with support before increasing the rollout.",
  "## Follow-up",
  "Update the checklist after each group receives the release.",
].join("\n\n");

function connectorRequest(warning: "short" | "long"): PendingRequest {
  const replacement = "Ship the retry fix after the checklist passes.";
  const long = warning === "long";
  return {
    id: warning,
    at: "2026-12-14T12:00:00Z",
    kind: "request",
    request: "approval",
    title: long
      ? "Codex wants to create a page in Notion"
      : "Codex wants to change a page in Notion",
    options: [
      { id: "allow", label: "Allow once" },
      { id: "always_allow", label: "Always allow in Chats" },
      { id: "deny", label: "Decline" },
    ],
    free_text: false,
    state: "pending",
    connector_approval: {
      connector: "notion",
      service: "Notion",
      place: "Release notes › Retry fix",
      before: null,
      exact: JSON.stringify(
        long ? { body: releaseNotes } : { replacement },
        null,
        2,
      ),
      preview: long
        ? { kind: "page", title: "Retry fix", markdown: releaseNotes }
        : { kind: "change", replacement },
    },
  };
}

function ConnectorWarningTray() {
  const [request, setRequest] = useState<PendingRequest | null>(null);
  const [drafts] = useState(() => new QuestionDrafts());
  const composer = useRef<HTMLTextAreaElement>(null);
  return (
    <div className="chats-workspace h-dvh">
      <section className="chat-pane" aria-label="Chat">
        <PaneHeader title="Review the retry fix" />
        <div className="chat-body">
          <div className="chat-reading">
            <div className="chat-col">
              <div className="flex flex-wrap gap-2 px-4">
                <Button
                  variant="edge"
                  size="control"
                  onClick={() => setRequest(connectorRequest("short"))}
                >
                  Short warning
                </Button>
                <Button
                  variant="edge"
                  size="control"
                  onClick={() => setRequest(connectorRequest("long"))}
                >
                  Long warning
                </Button>
              </div>
            </div>
          </div>
          <div className="chat-dock">
            <div className="chat-tray">
              <DockSlot className="chat-tray-top">
                <ActivityDock
                  chat={chatState({
                    id: "connector-warning",
                    title: "Review the retry fix",
                    activity: request ? "waiting" : "idle",
                  })}
                  requests={request ? [request] : []}
                  questionDrafts={drafts}
                  focusFirst
                  showQueue={false}
                  onLeave={() => composer.current?.focus()}
                  onAnswer={async () => setRequest(null)}
                />
              </DockSlot>
              <div className="chat-composer">
                <Textarea ref={composer} aria-label="Message" rows={2} />
              </div>
            </div>
          </div>
        </div>
      </section>
    </div>
  );
}

export const ConnectorApprovalWarnings: StoryObj<typeof meta> = {
  render: () => <ConnectorWarningTray />,
  parameters: {
    layout: "fullscreen",
    controls: { disable: true },
    docs: {
      description: {
        story:
          "Show the short or long warning to watch the approval arrive in the Chat tray. At a narrow viewport, scroll the warning and proposed content separately. Switch to Exact text for the full input, or press Escape to return to the composer. The decision buttons clear the local fixture.",
      },
    },
  },
  tags: [
    "canonical",
    "manifest",
    "intent-approval",
    "intent-connector-approval",
    "intent-approval-warning",
    "source:apps/desktop/src/features/chats/ActivityDock.tsx",
    "source:apps/desktop/src/features/chats/DockSlot.tsx",
    "check:apps/desktop/src/features/chats/ConnectorApprovalDetails.test.tsx",
    "check:apps/desktop/src/features/chats/DockMotion.test.tsx",
  ],
  play: async ({ canvas, userEvent }) => {
    await userEvent.click(
      canvas.getByRole("button", { name: "Short warning" }),
    );
    await expect(await canvas.findByRole("note")).toHaveTextContent(
      "This tool can’t read the current values",
    );
    await userEvent.click(canvas.getByRole("button", { name: "Long warning" }));
    await expect(
      await canvas.findByText(/Hidden characters can affect/),
    ).toBeVisible();
    await expect(
      canvas.getByRole("button", { name: /Allow once/ }),
    ).toBeVisible();
    await expect(canvas.getByRole("button", { name: /Decline/ })).toBeVisible();
  },
};
