// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import {
  ChatClientContext,
  type Step,
  type StepPicture,
  type TranscriptItem,
} from "./client";
import { ChatFilesContext } from "./files";
import { createMockChatClient } from "./mock-client";
import { TurnScreenshots } from "./TurnScreenshots";
import { turnScreenshots } from "./turn-screenshots";

afterEach(cleanup);

const page = "32d119ad-80f1-4638-abc3-786e1dc6325f";
const shot = (
  id: string,
  capture: StepPicture["capture"] = {
    page_id: page,
    theme: "light",
    viewport: { width: 640, height: 360 },
  },
): StepPicture => ({
  id,
  kind: "screenshot",
  width: 640,
  height: 360,
  capture,
});
const observation = (picture: StepPicture): Step => ({
  kind: "other",
  target: "Screenshot",
  state: "done",
  pictures: [picture],
});
const edit = (text: string): Step => ({
  kind: "edit",
  target: text,
  targets: [{ text }],
  state: "done",
});
const evidenceOf = (...steps: Step[]) =>
  turnScreenshots(
    steps.map((step, index): TranscriptItem => ({
      kind: "steps",
      id: `${index}`,
      at: "2027-01-02T12:00:00Z",
      steps: [step],
    })),
  );

test("pairs only the last look with the same page before any edit", () => {
  const before = observation(shot("before"));
  const after = observation(shot("after"));
  const firstEdit = edit("tests/first.test.ts");
  const unprovenLook = observation(shot("unknown", { theme: "light" }));
  const otherTheme = observation(
    shot("dark", { ...shot("dark").capture, theme: "dark" }),
  );
  const failed = { ...observation(shot("failed")), state: "failed" as const };
  const evidence = evidenceOf(
    before,
    firstEdit,
    after,
    edit("src/app.ts"),
    edit("tests/app.test.ts"),
    edit("src/app.ts"),
    failed,
  );
  expect(evidence).toMatchObject({
    before: { id: "before" },
    after: { id: "after" },
    changedSince: 1,
  });
  expect(evidenceOf(before, firstEdit, after, unprovenLook)).toMatchObject({
    before: undefined,
    after: { id: "unknown" },
  });
  expect(evidenceOf(before, firstEdit, after, otherTheme)).toMatchObject({
    before: undefined,
    after: { id: "dark" },
  });
  const unverified = observation({
    ...shot("unverified"),
    width: null,
    height: null,
  });
  expect(
    evidenceOf(before, firstEdit, after, unverified)?.before,
  ).toBeUndefined();
  expect(evidenceOf(before, after)?.before).toBeUndefined();
});

test.each(["before", "after"])(
  "loss of %s removes a pair and its sameness claim",
  async (lost) => {
    const client = createMockChatClient();
    let ids = ["before", "after", "another"];
    client.listStepPictures = async () => ids;
    client.readStepPicture = async () =>
      Uint8Array.of(137, 80, 78, 71, 13, 10, 26, 10);
    client.compareStepPictures = vi.fn(async () => ({
      same: true,
      region: null,
    }));
    const evidence = evidenceOf(
      observation(shot("before")),
      edit("app.css"),
      observation(shot("another")),
      observation(shot("after")),
      edit("another.css"),
    )!;
    const preview = vi.fn();
    render(
      <ChatClientContext value={client}>
        <ChatFilesContext value={{ folder: "demo", preview }}>
          <TurnScreenshots chatId="chat-1" evidence={evidence} />
        </ChatFilesContext>
      </ChatClientContext>,
    );
    expect(
      await screen.findByText("Before and after look the same"),
    ).toBeTruthy();
    expect(screen.getByText("1 file changed since")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "All 3 screenshots" }));
    expect(preview).toHaveBeenCalledWith(
      { kind: "pictures", pictureId: "after", title: "Screenshots" },
      expect.any(HTMLElement),
    );
    ids = ids.filter((id) => id !== lost);
    await waitFor(
      () => {
        expect(screen.queryByText("Before and after look the same")).toBeNull();
        expect(screen.queryByRole("button", { name: "Open after" })).toBeNull();
        expect(
          screen.getAllByRole("button", { name: "Open screenshot" }),
        ).toHaveLength(2);
      },
      { timeout: 2500 },
    );
    expect(client.compareStepPictures).toHaveBeenCalledExactlyOnceWith(
      "chat-1",
      "before",
      "after",
    );
  },
);
