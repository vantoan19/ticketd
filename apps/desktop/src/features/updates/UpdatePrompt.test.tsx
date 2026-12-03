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
import { useEffect } from "react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { StatusLineRegion } from "@/components/ui/status-line";
import {
  useStatusLine,
  type StatusLineMessage,
} from "@/components/ui/use-status-line";
import { workspaceClient } from "@/lib/api/workspace";
import type { UpdateInfo, UpdateSnapshot } from "./client";
import { UpdatesContext } from "./update-state";
import { UpdatePrompt } from "./UpdatePrompt";

vi.mock("@/lib/api/workspace", () => ({
  workspaceClient: { openLink: vi.fn() },
}));

beforeEach(() => {
  vi.mocked(workspaceClient.openLink).mockResolvedValue(undefined);
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

const sampleUpdate: UpdateInfo = {
  version: "0.3.0",
  release_url: "https://github.com/vantoan19/ticketd/releases/tag/v0.3.0",
  upgrades_workspace: false,
};

function renderPrompt(
  snapshot: UpdateSnapshot,
  options?: {
    suppressed?: boolean;
    openRestart?: (update: UpdateInfo) => void;
    dismiss?: (version: string) => Promise<void>;
    onStatusReady?: (show: (message: StatusLineMessage) => void) => void;
  },
) {
  function StatusBridge() {
    const { show } = useStatusLine();
    useEffect(() => {
      options?.onStatusReady?.(show);
    }, [show]);
    return null;
  }

  const prompt = (snapshot: UpdateSnapshot) => (
    <UpdatesContext
      value={{
        snapshot,
        setAutomatic: async () => {},
        openRestart: options?.openRestart ?? vi.fn(),
        dismiss: options?.dismiss ?? vi.fn(async () => {}),
      }}
    >
      <StatusLineRegion>
        <StatusBridge />
        <UpdatePrompt suppressed={options?.suppressed} />
      </StatusLineRegion>
    </UpdatesContext>
  );
  const view = render(prompt(snapshot));
  return {
    ...view,
    setSnapshot: (next: UpdateSnapshot) => view.rerender(prompt(next)),
  };
}

it("announces a background update through an already mounted polite region", () => {
  const options = {
    automatic: true,
    dismissed: false,
    install_on_quit: true,
  };
  const { container, setSnapshot } = renderPrompt({
    ...options,
    revision: 1,
    status: "idle",
  });
  const live = container.querySelector('[aria-live="polite"]');
  expect(live?.textContent).toBe("");

  setSnapshot({
    ...options,
    revision: 2,
    status: "ready",
    update: sampleUpdate,
  });
  expect(live?.textContent).toMatch(/^Update ready v0\.3\.0\./);
  expect(screen.getByRole("region", { name: "Update ready" })).toBeTruthy();
});

it("renders ready updates in FloatingPromptCard with What's new, Restart, and Dismiss", () => {
  const openRestart = vi.fn();
  const dismiss = vi.fn(async () => {});
  renderPrompt(
    {
      revision: 1,
      automatic: true,
      dismissed: false,
      install_on_quit: true,
      status: "ready",
      update: sampleUpdate,
    },
    { openRestart, dismiss },
  );

  const card = screen.getByRole("region", { name: "Update ready" });
  expect(within(card).getByText("v0.3.0")).toBeTruthy();

  fireEvent.click(within(card).getByRole("button", { name: "What’s new" }));
  expect(workspaceClient.openLink).toHaveBeenCalledWith(
    sampleUpdate.release_url,
  );

  fireEvent.click(within(card).getByRole("button", { name: "Restart" }));
  expect(openRestart).toHaveBeenCalledWith(sampleUpdate);

  fireEvent.click(within(card).getByRole("button", { name: "Dismiss" }));
  expect(dismiss).toHaveBeenCalledWith("0.3.0");
});

it("renders manual_install updates with Download .deb primary action", () => {
  renderPrompt({
    revision: 1,
    automatic: true,
    dismissed: false,
    install_on_quit: false,
    status: "manual_install",
    update: sampleUpdate,
  });

  const card = screen.getByRole("region", { name: "Update available" });
  expect(within(card).getByText("v0.3.0")).toBeTruthy();
  fireEvent.click(within(card).getByRole("button", { name: "Download .deb" }));
  expect(workspaceClient.openLink).toHaveBeenCalledWith(
    sampleUpdate.release_url,
  );
});

it("renders download_failed updates as an attention alert with Details popover and Download action", async () => {
  renderPrompt({
    revision: 1,
    automatic: true,
    dismissed: false,
    install_on_quit: false,
    status: "download_failed",
    update: sampleUpdate,
    error: "TLS handshake failed",
    verification_failed: false,
  });

  const card = screen.getByRole("alert", { name: "Couldn’t download update" });
  expect(within(card).getByText("v0.3.0")).toBeTruthy();
  expect(within(card).queryByText(/TLS handshake failed/)).toBeNull();

  fireEvent.click(within(card).getByRole("button", { name: "Details" }));
  const details = await screen.findByRole("dialog", {
    name: "Failure details",
  });
  expect(details.textContent).toContain("TLS handshake failed");

  fireEvent.click(within(card).getByRole("button", { name: "Download" }));
  expect(workspaceClient.openLink).toHaveBeenCalledWith(
    sampleUpdate.release_url,
  );
});

it("stays visible alongside a transient StatusLine and surfaces openLink failures in StatusLine", async () => {
  let showStatus: (message: StatusLineMessage) => void = () => {};
  vi.mocked(workspaceClient.openLink).mockRejectedValueOnce(
    new Error("no browser"),
  );
  renderPrompt(
    {
      revision: 1,
      automatic: true,
      dismissed: false,
      install_on_quit: false,
      status: "ready",
      update: sampleUpdate,
    },
    { onStatusReady: (show) => (showStatus = show) },
  );

  act(() => {
    showStatus({ message: "Moved T-1 to Done", undo: () => {} });
  });
  expect(screen.getByRole("status").textContent).toContain("Moved T-1 to Done");
  const card = screen.getByRole("region", { name: "Update ready" });
  expect(within(card).getByRole("button", { name: "Restart" })).toBeTruthy();

  fireEvent.click(within(card).getByRole("button", { name: "What’s new" }));
  await waitFor(() =>
    expect(screen.getByRole("alert").textContent).toContain("Couldn't"),
  );
  // The update prompt card remains visible while the StatusLine shows the error.
  expect(screen.getByRole("region", { name: "Update ready" })).toBeTruthy();
});

it("hides when suppressed or dismissed", () => {
  const { rerender } = render(
    <UpdatesContext
      value={{
        snapshot: {
          revision: 1,
          automatic: true,
          dismissed: false,
          install_on_quit: false,
          status: "ready",
          update: sampleUpdate,
        },
        setAutomatic: async () => {},
        openRestart: vi.fn(),
        dismiss: vi.fn(async () => {}),
      }}
    >
      <UpdatePrompt suppressed />
    </UpdatesContext>,
  );

  expect(screen.queryByRole("region", { name: "Update ready" })).toBeNull();

  rerender(
    <UpdatesContext
      value={{
        snapshot: {
          revision: 2,
          automatic: true,
          dismissed: true,
          install_on_quit: false,
          status: "ready",
          update: sampleUpdate,
        },
        setAutomatic: async () => {},
        openRestart: vi.fn(),
        dismiss: vi.fn(async () => {}),
      }}
    >
      <UpdatePrompt suppressed={false} />
    </UpdatesContext>,
  );
  expect(screen.queryByRole("region", { name: "Update ready" })).toBeNull();
});
