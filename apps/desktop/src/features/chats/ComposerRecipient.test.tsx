// @vitest-environment jsdom
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { Composer } from "@/features/chats/Composer";
import type { AgentChoice } from "@/features/chats/recipient";

afterEach(cleanup);

const reviewer: AgentChoice = {
  id: "agent-reviewer",
  name: "Reviewer",
  handle: "reviewer",
};
const payments: AgentChoice = {
  id: "agent-payments",
  name: "Payments",
  handle: "payments",
};

function setup({
  agents = [reviewer, payments],
  turnRecipient,
  steers,
}: {
  agents?: AgentChoice[];
  turnRecipient?: string | null;
  steers?: boolean;
} = {}) {
  const onSend = vi.fn(async () => {});
  const onQueue = vi.fn(async () => {});
  const files = vi.fn(async (query: string) =>
    "reviewer.md".includes(query)
      ? [{ path: "reviewer.md", folder: false }]
      : [],
  );
  const view = (next: AgentChoice[]) => (
    <Composer
      placeholder="Message"
      {...(turnRecipient !== undefined && { turnRecipient })}
      controls={(text) => ({
        send: "send",
        enabled: text.trim() !== "",
        ...(steers !== undefined && { steers }),
      })}
      mentions={{
        records: async () => [],
        linked: [],
        folder: { name: "Mori", files },
        agents: next,
        harness: "Codex",
      }}
      onSend={onSend}
      onQueue={onQueue}
    />
  );
  const rendered = render(view(agents));
  const box = screen.getByRole<HTMLTextAreaElement>("textbox", {
    name: "Message",
  });
  return {
    box,
    onSend,
    onQueue,
    user: userEvent.setup(),
    withAgents: (next: AgentChoice[]) => rendered.rerender(view(next)),
  };
}

/** The composer's choice of who the next message is for. */
const chip = (name: string) =>
  screen.queryByRole("button", {
    name: `Sending to ${name}. Choose an Agent`,
  });

test("offers a same-named Agent and file in separate groups and picks the Agent without sending", async () => {
  const { box, user, onSend } = setup();
  await user.type(box, "Check this @review");
  await screen.findByRole("option", { name: /reviewer\.md/ });
  expect(screen.getByRole("group", { name: "Agents" }).textContent).toContain(
    "Reviewer",
  );
  expect(
    screen.getByRole("group", { name: "Files in Mori" }).textContent,
  ).toContain("reviewer.md");
  await user.keyboard("{Enter}");
  expect(box.value).toBe("Check this ");
  expect(chip("Reviewer")).toBeTruthy();
  expect(onSend).not.toHaveBeenCalled();
});

test("picks the same-named file from its own group and keeps ordinary Chat", async () => {
  const { box, user, onSend } = setup();
  await user.type(box, "@review");
  await screen.findByRole("option", { name: /reviewer\.md/ });
  await user.keyboard("{ArrowDown}{Enter}");
  expect(box.value).toBe("reviewer.md ");
  expect(chip("Reviewer")).toBeNull();
  await user.keyboard("{Enter}");
  expect(onSend).toHaveBeenCalledWith("reviewer.md", []);
});

test("sends to the chosen Agent and keeps them for the follow-up until removed", async () => {
  const { box, user, onSend } = setup();
  await user.type(box, "@pay");
  await user.keyboard("{Enter}");
  await user.type(box, "Is it safe?{Enter}");
  expect(onSend).toHaveBeenLastCalledWith(
    "Is it safe?",
    [],
    undefined,
    "agent-payments",
  );
  await waitFor(() => expect(box.value).toBe(""));
  expect(chip("Payments")).toBeTruthy();
  await user.click(chip("Payments")!);
  await user.click(
    screen.getByRole("menuitem", { name: "Stop asking Payments" }),
  );
  await user.type(box, "Thanks{Enter}");
  expect(onSend).toHaveBeenLastCalledWith("Thanks", []);
});

test("changes who is asked from the composer, and Escape leaves it alone", async () => {
  const { box, user, onSend } = setup();
  await user.type(box, "@review");
  await user.keyboard("{Enter}");
  await user.type(box, "Look at the retry");
  await user.click(chip("Reviewer")!);
  await user.keyboard("{Escape}");
  expect(chip("Reviewer")).toBeTruthy();
  await user.click(chip("Reviewer")!);
  await user.click(screen.getByRole("menuitemradio", { name: /Payments/ }));
  expect(chip("Payments")).toBeTruthy();
  expect(box.value).toBe("Look at the retry");
  expect(onSend).not.toHaveBeenCalled();
});

test("pasting a handle chooses nobody and sends nothing", async () => {
  const { box, user, onSend } = setup();
  await user.click(box);
  await user.paste("@reviewer");
  await user.keyboard("{Escape}");
  expect(chip("Reviewer")).toBeNull();
  expect(onSend).not.toHaveBeenCalled();
  expect(box.value).toBe("@reviewer");
});

test("holds the draft when the chosen Agent is no longer available", async () => {
  const { box, user, onSend, withAgents } = setup();
  await user.type(box, "@review");
  await user.keyboard("{Enter}");
  await user.type(box, "Once more");
  withAgents([payments]);
  expect(screen.getByRole("alert").textContent).toContain(
    "Reviewer is no longer available",
  );
  await user.type(box, "{Enter}");
  expect(onSend).not.toHaveBeenCalled();
  expect(box.value).toBe("Once more");
});

test("cannot steer a turn that answers someone else", async () => {
  const { box, user, onSend, onQueue } = setup({
    turnRecipient: null,
    steers: true,
  });
  await user.type(box, "@review");
  await user.keyboard("{Enter}");
  await user.type(box, "And this?");
  await user.keyboard("{Meta>}{Enter}{/Meta}");
  expect(onSend).not.toHaveBeenCalled();
  expect(onQueue).not.toHaveBeenCalled();
});

test("offers no Agent controls without saved Agents", async () => {
  const { box, user } = setup({ agents: [] });
  expect(screen.queryByRole("button", { name: /Choose an Agent/ })).toBeNull();
  await user.type(box, "@review");
  await screen.findByRole("option", { name: /reviewer\.md/ });
  expect(screen.queryByRole("group", { name: "Agents" })).toBeNull();
});
