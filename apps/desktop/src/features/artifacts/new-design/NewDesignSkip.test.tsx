// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vitest";
import { QuestionParts } from "@/features/chats/QuestionParts";
import { MainObjectTabsContext } from "@/features/tabs/main-object-tabs-context";
import { createOwnerTabsRegistry } from "@/features/tabs/owner-tabs";
import { TestReads } from "@/lib/workspace-reads/testing";
import { NewDesignSkip } from "./NewDesignHold";
import { newDesignTarget } from "./new-design-tab";

afterEach(() => {
  cleanup();
  clearMocks();
});

function beside(screens: number, children: React.ReactNode) {
  const registry = createOwnerTabsRegistry();
  const owner = registry.forOwner({ kind: "chat", id: "one" });
  owner.open(newDesignTarget("one"), { keep: true });
  const read = vi.fn();
  mockIPC((cmd, args) => {
    if (cmd !== "design_new") return null;
    read(args);
    return {
      asked: true,
      screens,
      stopped: false,
      title: null,
      attempt_id: null,
      artifact_id: null,
    };
  });
  render(
    <TestReads>
      <MainObjectTabsContext value={{ registry, extensions: {} }}>
        {children}
      </MainObjectTabsContext>
    </TestReads>,
  );
  return read;
}

test("Skip belongs only to the Chat asking about the empty Design", async () => {
  const answer = vi.fn();
  const read = beside(
    0,
    <>
      <NewDesignSkip chatId="other" busy={false} onSkip={answer} />
      <NewDesignSkip chatId="one" busy={false} onSkip={answer} />
    </>,
  );
  const skip = await screen.findByRole("button", { name: "Skip" });
  skip.focus();
  await userEvent.keyboard("{Enter}");
  expect(answer).toHaveBeenCalledTimes(1);
  expect(read.mock.calls.every(([args]) => args.chatId === "one")).toBe(true);
});

test("A question after the first screen has no Design shortcut", async () => {
  const read = beside(
    1,
    <NewDesignSkip chatId="one" busy={false} onSkip={vi.fn()} />,
  );
  await waitFor(() => expect(read).toHaveBeenCalled());
  expect(screen.queryByRole("button", { name: "Skip" })).toBeNull();
});

test("Skipping one part keeps the answers to the others", async () => {
  const send = vi.fn();
  beside(
    0,
    <QuestionParts
      chatId="one"
      parts={["Who?", "Where?"].map((id) => ({
        id,
        prompt: id,
        options: [],
        multi_select: false,
      }))}
      draft={{
        open: "Where?",
        answers: { "Who?": { values: [], other: "Customers" } },
      }}
      onDraft={vi.fn()}
      onSend={send}
      onLeave={vi.fn()}
      sending={false}
    />,
  );
  await userEvent.click(await screen.findByRole("button", { name: "Skip" }));
  expect(send).toHaveBeenCalledWith([
    { question_id: "Who?", values: ["Customers"] },
    { question_id: "Where?", values: ["Skip"] },
  ]);
});
