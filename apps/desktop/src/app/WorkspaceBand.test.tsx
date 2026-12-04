// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { structured } from "@/lib/api/bridge-failure";
import { clearWorkspaceFailure } from "@/lib/workspace-state";
import { WorkspaceBand } from "./WorkspaceBand";
import { WorkspaceNotice } from "./WorkspaceNotice";

afterEach(() => {
  cleanup();
  clearWorkspaceFailure();
});

const fail = (code: string) =>
  act(async () => {
    await structured(Promise.reject({ code, message: `raw ${code}` })).catch(
      () => {},
    );
  });
const succeed = () =>
  act(async () => {
    await structured(Promise.resolve(1));
  });

test("workspace failures remain visible across successful reads until recovery", async () => {
  render(<WorkspaceBand onRetry={() => {}} />);
  await fail("workspace_locked");
  expect(
    screen.getByText(/Another ticketd operation is using this workspace/),
  ).toBeTruthy();
  // The raw text waits under Details.
  expect(screen.queryByText("raw workspace_locked")).toBeNull();
  await succeed();
  expect(
    screen.getByText(/Another ticketd operation is using this workspace/),
  ).toBeTruthy();

  // Reads still succeed on a read-only workspace, so only Retry ends it.
  await fail("workspace_read_only");
  await succeed();
  expect(
    screen.getByText("This workspace is read-only. Changes can't be saved."),
  ).toBeTruthy();
  // An ordinary failure never raises the band.
  clearWorkspaceFailure();
  await fail("not_found");
  expect(screen.queryByRole("status")).toBeNull();
});

test("WorkspaceNotice puts Details bottom-left and Retry bottom-right in an F2 PopoverFooter while docked WorkspaceBand stays compact", async () => {
  const onRetry = vi.fn();
  render(
    <>
      <WorkspaceBand onRetry={onRetry} />
      <WorkspaceNotice label="Workspace read-only">
        <WorkspaceBand onRetry={onRetry} />
      </WorkspaceNotice>
    </>,
  );
  await fail("workspace_read_only");
  // Docked band never renders a PopoverFooter.
  expect(document.querySelector('[data-slot="popover-footer"]')).toBeNull();

  fireEvent.click(screen.getByRole("button", { name: "Workspace read-only" }));
  const popover = await screen.findByRole("dialog", {
    name: "Workspace notice",
  });
  const footer = popover.querySelector('[data-slot="popover-footer"]');
  expect(footer?.getAttribute("data-variant")).toBe("actions");
  expect(
    footer
      ?.querySelector('[data-slot="popover-footer-leading"]')
      ?.contains(within(popover).getByRole("button", { name: "Details" })),
  ).toBe(true);
  const retry = within(popover).getByRole("button", { name: "Retry" });
  expect(
    footer
      ?.querySelector('[data-slot="popover-footer-trailing"]')
      ?.contains(retry),
  ).toBe(true);

  fireEvent.click(retry);
  await waitFor(() => expect(onRetry).toHaveBeenCalledTimes(1));
});
