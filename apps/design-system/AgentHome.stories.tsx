import type { Meta, StoryObj } from "@storybook/react-vite";
import { expect, within } from "storybook/test";
import { useState } from "react";
import { ChatClientContext } from "@/features/chats/client";
import { createMockChatClient } from "@/features/chats/mock-client";
import { NewChat } from "@/features/chats/NewChat";
import "@/features/chats/chats.css";

function AgentHome({ name }: { name: string }) {
  const [client] = useState(() => createMockChatClient());
  return (
    <ChatClientContext value={client}>
      <div className="flex h-dvh min-h-0">
        <NewChat
          expanded={false}
          single={false}
          resting
          onExpand={() => {}}
          onReturn={() => {}}
          onClose={() => {}}
          onCreated={() => {}}
          home={{
            agentId: "example-agent",
            avatar: "owl",
            name,
            handle: "planner",
            description:
              "Turns a goal into small tickets and puts them in order.",
            replaces: null,
            harness: "claude-code",
            model: "default",
          }}
        />
      </div>
    </ChatClientContext>
  );
}

const meta = {
  title: "Product Examples/Agent Home",
  component: AgentHome,
  args: { name: "Planner" },
  tags: ["autodocs"],
  parameters: {
    layout: "fullscreen",
    docs: {
      description: {
        component:
          "The Agent face names the recipient before the model. A suggested start fills the draft. Change the model or permissions with the same controls used in Chats. Choices apply to this Home Chat and leave the saved Agent profile intact. The example uses a local mock Chat client.",
      },
    },
  },
} satisfies Meta<typeof AgentHome>;
export default meta;
type Story = StoryObj<typeof meta>;

export const FirstMessage: Story = {
  tags: [
    "canonical",
    "manifest",
    "intent-agent-home",
    "intent-agent-recipient",
    "intent-choose-model",
    "intent-chat-permissions",
  ],
  play: async ({ args, canvas, userEvent }) => {
    const draft = canvas.getByRole("textbox", {
      name: `Message ${args.name}…`,
    });
    await expect(
      canvas.getByRole("img", { name: `Sending to ${args.name}` }),
    ).toBeVisible();
    await userEvent.click(
      canvas.getByRole("button", { name: "Review a spec" }),
    );
    await expect(draft).toHaveValue("What could go wrong with this spec? ");
    await userEvent.click(
      await canvas.findByRole("button", { name: /Claude Code, model Opus/ }),
    );
    const page = within(draft.ownerDocument.body);
    await expect(
      await page.findByRole("dialog", { name: "Harness and model" }),
    ).toBeVisible();
    await userEvent.keyboard("{Escape}");
    await expect(draft).toHaveFocus();
  },
};

export const LongName: Story = {
  args: {
    name: "Planning and release coordination for accessibility improvements",
  },
};
