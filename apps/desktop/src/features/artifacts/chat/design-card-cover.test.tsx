// @vitest-environment jsdom
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { DesignCardCover } from "./DesignCardCover";

let intersect: (near: boolean) => void;

beforeEach(() => {
  vi.stubGlobal(
    "IntersectionObserver",
    class {
      constructor(report: (entries: { isIntersecting: boolean }[]) => void) {
        intersect = (near) => report([{ isIntersecting: near }]);
      }
      observe() {}
      disconnect() {}
    },
  );
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(428);
});

afterEach(() => {
  cleanup();
  clearMocks();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const screenOf = (id: string) => ({
  id,
  title: id,
  width: 340,
  height: 648,
  destination: { file: `${id}.html`, query: "", hash: "" },
});

test("a Design's card draws three inert screens only while it is near", async () => {
  const token = "a".repeat(64);
  const calls: string[] = [];
  mockIPC((command) => {
    calls.push(command);
    if (command === "artifact_design")
      return {
        status: "ready",
        design: {
          screens: ["bag", "payment", "receipt", "extra"].map(screenOf),
          states: [],
          flows: [],
        },
      };
    if (command === "open_artifact_preview")
      return {
        url: `http://127.0.0.1:4000/p/${token}/bag.html`,
        origin: "http://127.0.0.1:4000",
        token,
        nonce: "b".repeat(64),
        linkNonce: "c".repeat(64),
        pages: [],
      };
    return null;
  });
  const { container } = render(
    <DesignCardCover
      artifactId="art-1"
      versionId="v1"
      fallback={<i data-testid="picture" />}
    />,
  );
  const frames = () => container.querySelectorAll("iframe");
  // Nothing is opened for a card nobody is near.
  expect(calls).toEqual([]);
  act(() => intersect(true));
  await vi.waitFor(() => expect(frames()).toHaveLength(3));
  for (const frame of frames()) expect(frame.hasAttribute("inert")).toBe(true);
  act(() => intersect(false));
  expect(frames()).toHaveLength(0);
  expect(container.querySelector("[data-testid=picture]")).not.toBeNull();
  await vi.waitFor(() => expect(calls).toContain("close_html_preview"));
});
