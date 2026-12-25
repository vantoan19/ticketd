// @vitest-environment jsdom
import { cleanup, render, renderHook } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  OnWorkspaceChange,
  WorkspaceChangeProvider,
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

describe("useWorkspaceChange and OnWorkspaceChange", () => {
  it("skips redraws when follow is false and runs OnWorkspaceChange without redrawing its parent", () => {
    const run = vi.fn();
    let idleDraws = 0;
    let hostDraws = 0;
    function Idle() {
      idleDraws += 1;
      return <output>{useWorkspaceChange(false)}</output>;
    }
    function Host() {
      hostDraws += 1;
      return (
        <>
          <Idle />
          <OnWorkspaceChange run={run} />
        </>
      );
    }
    const content = <Host />;
    const { rerender } = render(
      <WorkspaceChangeProvider value={0}>{content}</WorkspaceChangeProvider>,
    );
    idleDraws = 0;
    hostDraws = 0;
    rerender(
      <WorkspaceChangeProvider value={1}>{content}</WorkspaceChangeProvider>,
    );
    expect(idleDraws).toBe(0);
    expect(hostDraws).toBe(0);
    expect(run).toHaveBeenCalledTimes(1);
  });
});
