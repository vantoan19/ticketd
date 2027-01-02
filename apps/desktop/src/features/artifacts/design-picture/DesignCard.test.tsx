// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { TestReads } from "@/lib/workspace-reads/testing";
import { DesignCard } from "./DesignCard";

beforeEach(() => vi.useFakeTimers({ shouldAdvanceTime: true }));

afterEach(() => {
  cleanup();
  clearMocks();
  vi.useRealTimers();
});

const screenOf = (id: string) => ({
  id,
  title: id,
  width: 390,
  height: 720,
  destination: { file: `${id}.html`, query: "", hash: "" },
});

function card(answers: unknown[]) {
  const asked: unknown[] = [];
  mockIPC((command, args) => {
    if (command === "artifact_design")
      return {
        status: "ready",
        design: {
          screens: ["bag", "payment"].map(screenOf),
          states: [],
          flows: [],
        },
      };
    if (command === "design_picture") {
      asked.push(args);
      return answers.length > 1 ? answers.shift() : answers[0];
    }
    return undefined;
  });
  const { container } = render(
    <DesignCard
      artifactId="art-1"
      versionId="v1"
      title="Checkout"
      facts={["v1"]}
      label="Open Checkout, v1"
      onOpen={() => {}}
    />,
    { wrapper: TestReads },
  );
  return { asked, picture: () => container.querySelector("img") };
}

test("a Design's card holds a frame until its picture is there", async () => {
  const { asked, picture } = card([
    { status: "later" },
    { status: "ready", url: "data:image/png;base64,AAAA" },
  ]);
  expect(
    await screen.findByRole("button", { name: "Open Checkout, v1, 2 screens" }),
  ).toBeTruthy();
  await vi.waitFor(() => expect(asked).toHaveLength(1));
  expect(asked[0]).toEqual({
    artifactId: "art-1",
    versionId: "v1",
    screen: null,
    width: 640,
    dark: false,
  });
  expect(picture()).toBeNull();
  await act(() => vi.advanceTimersByTimeAsync(2_000));
  await vi.waitFor(() =>
    expect(picture()?.getAttribute("src")).toBe("data:image/png;base64,AAAA"),
  );
});

test("without pictures the card shows the Design's mark and no frame", async () => {
  const { picture, asked } = card([{ status: "unavailable" }]);
  await vi.waitFor(() => expect(asked).toHaveLength(1));
  await vi.waitFor(() =>
    expect(document.querySelector(".design-picture")).toBeNull(),
  );
  expect(picture()).toBeNull();
  expect(screen.getByRole("button").querySelector("svg")).not.toBeNull();
});
