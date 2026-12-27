// @vitest-environment jsdom
import { cleanup, render, renderHook } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  WorkspaceChangeProvider,
  useLatchedWorkspaceChange,
  useOnWorkspaceChange,
  useWorkspaceChange,
} from "./workspace-change";

afterEach(cleanup);

describe("useOnWorkspaceChange", () => {
  it("delivers a change made while disabled once enabled again (H2)", () => {
    const callback = vi.fn();
    let version = 0;
    const wrapper = ({ children }: { children: ReactNode }) => (
      <WorkspaceChangeProvider value={version}>
        {children}
      </WorkspaceChangeProvider>
    );
    const { rerender } = renderHook(
      ({ enabled }) => useOnWorkspaceChange(callback, enabled),
      { initialProps: { enabled: false }, wrapper },
    );
    version = 1;
    rerender({ enabled: false });
    expect(callback).not.toHaveBeenCalled();
    rerender({ enabled: true });
    expect(callback).toHaveBeenCalledTimes(1);
  });
});

describe("useWorkspaceChange and useLatchedWorkspaceChange", () => {
  it("skips redraws when follow is false", () => {
    let idleDraws = 0;
    function Idle() {
      idleDraws += 1;
      return <output>{useWorkspaceChange(false)}</output>;
    }
    const content = <Idle />;
    const { rerender } = render(
      <WorkspaceChangeProvider value={0}>{content}</WorkspaceChangeProvider>,
    );
    idleDraws = 0;
    rerender(
      <WorkspaceChangeProvider value={1}>{content}</WorkspaceChangeProvider>,
    );
    expect(idleDraws).toBe(0);
  });

  it("keeps the last version while paused without redrawing, then catches up", () => {
    let draws = 0;
    const seen: number[] = [];
    function Watcher({ follow }: { follow: boolean }) {
      draws += 1;
      const version = useLatchedWorkspaceChange(follow);
      seen.push(version);
      return <output>{version}</output>;
    }
    const { rerender, getByText } = render(
      <WorkspaceChangeProvider value={1}>
        <Watcher follow />
      </WorkspaceChangeProvider>,
    );
    expect(getByText("1")).toBeTruthy();

    // Pause while changes advance: no redraws and version stays latched at 1.
    const paused = <Watcher follow={false} />;
    rerender(
      <WorkspaceChangeProvider value={1}>{paused}</WorkspaceChangeProvider>,
    );
    draws = 0;
    rerender(
      <WorkspaceChangeProvider value={3}>{paused}</WorkspaceChangeProvider>,
    );
    expect(draws).toBe(0);
    expect(getByText("1")).toBeTruthy();

    // Resume: immediately catches up to 3.
    rerender(
      <WorkspaceChangeProvider value={3}>
        <Watcher follow />
      </WorkspaceChangeProvider>,
    );
    expect(getByText("3")).toBeTruthy();
    expect(seen.at(-1)).toBe(3);
  });
});
