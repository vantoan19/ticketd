// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { kindCounts } from "@/features/chats/background-tasks";
import { diffstat, type TurnRow } from "@/features/chats/model";
import { stripWords } from "@/features/chats/sub-agents";
import { JumpToLatest } from "@/features/chats/Transcript";
import { TranscriptCrowd } from "@/features/chats/TranscriptCrowd";

afterEach(cleanup);

test("a crowd is one line with counts, and only what failed shows", () => {
  const rows = ["running", "running", "completed", "failed"].map(
    (status, index) =>
      ({
        kind: "sub_agent",
        key: `row-${index}`,
        kept: true,
        item: { sub_agent: `agent-${index}`, status },
      }) as unknown as TurnRow,
  );
  render(
    <TranscriptCrowd id="c:crowd" kind="sub-agents" rows={rows}>
      {(row) => <p key={row.key}>{row.key}</p>}
    </TranscriptCrowd>,
  );
  const line = screen.getByRole("button", {
    name: "4 sub-agents · 2 running · 1 done · 1 failed",
  });
  expect(screen.getAllByText(/^row-/).map((row) => row.textContent)).toEqual([
    "row-3",
  ]);
  fireEvent.click(line);
  expect(screen.getAllByText(/^row-/)).toHaveLength(4);
});

test("the jump button counts the replies since the reader left", () => {
  const reply = (id: string) =>
    ({ id, kind: "response" }) as unknown as Parameters<
      typeof JumpToLatest
    >[0]["items"][number];
  const view = (shown: boolean, ...ids: string[]) => (
    <JumpToLatest shown={shown} items={ids.map(reply)} onJump={() => {}} />
  );
  const { rerender } = render(view(false, "r1"));
  rerender(view(true, "r1"));
  expect(screen.getByRole("button").textContent).toBe("Jump to latest");
  // Earlier history loads above the last reply read, and does not count.
  rerender(view(true, "r0", "r1", "r2", "r3"));
  expect(screen.getByRole("button").textContent).toBe(
    "Jump to latest2 new replies",
  );
});

test("counts read as one number, with commas and with who needs you", () => {
  expect(
    kindCounts([{ kind: "command" }, { kind: "daemon" }, { kind: "monitor" }]),
  ).toBe("3 background tasks");
  expect(diffstat(2310, 1984)).toBe("+2,310 −1,984");
  expect(stripWords(4, 1)).toBe("1 sub-agent needs you · 3 working");
  expect(stripWords(1, 1)).toBe("1 sub-agent needs you");
  expect(stripWords(2, 0)).toBe("2 sub-agents working");
});
