import type { Meta, StoryObj } from "@storybook/react-vite";
import { AgentWork } from "./AgentWork";

const meta = {
  title: "Scenario Patterns/Human and AI/Agent work",
  component: AgentWork,
  tags: ["autodocs"],
  args: { start: "new", stacked: false },
  argTypes: { start: { control: false } },
  parameters: {
    layout: "fullscreen",
    docs: {
      story: { inline: false, height: "620px" },
      description: {
        component: [
          "Use this local rehearsal to review a sample report with an agent. Tool output, replies and checks are fixed examples. No command runs and no message leaves this page.",
          "**Required** — Show what completed and what still needs a person. Keep the request and evidence on screen after a failure. Wait for an explicit decision before accepting a change.",
          "**Default** — Press Enter to send the request. Expand Read report to inspect and copy the command and its output. Narrow the pane to reveal Wrap when the log line no longer fits. Continue pauses for a choice. Review the numbered diff and approve, or add a comment and send it back. Escape preserves a review draft. In desktop Chat, a commit row shows the title, identifier, size and check failure. Open the row to see the details. Double-click or press Enter on a Chat preview tab to keep it before opening another result.",
          "**Flexible** — Resume interrupted work at the last completed step. Retry only the failed check. Use the [conversation layout](./?path=/story/layout-patterns-conversation--stacked) to return to the chat list.",
          "[Chat guidance](https://github.com/vantoan19/ticketd/blob/main/docs/design/layout-and-motion.md#native-chat-and-first-run) · [Source](https://github.com/vantoan19/ticketd/blob/main/apps/design-system/AgentWork.tsx)",
        ].join("\n\n"),
      },
    },
  },
} satisfies Meta<typeof AgentWork>;
export default meta;
type Story = StoryObj<typeof meta>;

export const Start: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-start-agent-work",
    "intent-start-chat",
    "intent-human-ai-collaboration",
  ],
};
/** Inspect the tool result or interrupt the sample before the agent asks a question. */
export const Progress: Story = {
  args: { start: "working" },
  tags: [
    "canonical",
    "manifest",
    "intent-agent-progress",
    "intent-tool-calls-and-results",
    "intent-tool-output",
  ],
};
export const Request: Story = {
  args: { start: "question" },
  tags: [
    "canonical",
    "manifest",
    "intent-human-input",
    "intent-answer-request",
  ],
};
/** Inspect verification output, then open the review. A returned change comes back with the sample date added. */
export const Review: Story = {
  args: { start: "review" },
  tags: [
    "canonical",
    "manifest",
    "intent-review-changes",
    "intent-approval",
    "intent-send-back",
    "intent-evidence",
    "intent-verification-results",
  ],
};
export const Interrupted: Story = {
  args: { start: "interrupted" },
  tags: [
    "canonical",
    "manifest",
    "intent-resume-work",
    "intent-interrupted-work",
  ],
};
export const Failed: Story = {
  args: { start: "failed" },
  tags: [
    "canonical",
    "manifest",
    "intent-failed-work",
    "intent-retry-verification",
  ],
};
