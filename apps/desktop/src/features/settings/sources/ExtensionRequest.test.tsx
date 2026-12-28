// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import { sourcesClient, onExtensionRequest } from "@/lib/api/sources";
import { StatusLineRegion } from "@/components/ui/status-line";
import { ExtensionRequest } from "./ExtensionRequest";

vi.mock("@/lib/api/sources", async (original) => ({
  ...(await original<typeof import("@/lib/api/sources")>()),
  onExtensionRequest: vi.fn(),
  sourcesClient: {
    addExtension: vi.fn(),
    cancelExtension: vi.fn().mockResolvedValue(undefined),
  },
}));

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

test.each([false, true])(
  "a command needs a decision in the window (development %s)",
  async (development) => {
    const extension = {
      id: "paper-trail",
      version: "0.4.0",
      path: development ? "/work/paper" : "/registry/copy",
      origin: development ? undefined : "/work/paper",
      development,
      command: "node source.mjs",
      hosts: ["paper.mori.example"],
    };
    vi.mocked(onExtensionRequest).mockImplementation(async (show) => {
      show({
        token: "held",
        extension,
        executable: "node",
        args: ["source.mjs"],
        saved_keys: development ? [] : ["Paper Trail"],
      });
      return () => {};
    });
    vi.mocked(sourcesClient.addExtension).mockResolvedValue(extension);
    const onAdded = vi.fn();
    render(<ExtensionRequest onAdded={onAdded} />);
    const verb = development ? "Link" : "Add";
    const dialog = await screen.findByRole("dialog", {
      name: `${verb} Paper Trail as a ticket source?`,
    });
    const cancel = within(dialog).getByRole("button", { name: "Cancel" });
    await waitFor(() => expect(document.activeElement).toBe(cancel));
    expect(dialog.textContent).toContain("A command asks for this.");
    expect(dialog.textContent).toContain("/work/paper");
    expect(dialog.textContent).toContain(
      development
        ? "None saved for Paper Trail"
        : "Gets the one you saved for Paper Trail",
    );
    expect(
      !!within(dialog).queryByText("Later ones run without asking you"),
    ).toBe(development);
    expect(sourcesClient.addExtension).not.toHaveBeenCalled();
    if (development) {
      vi.mocked(sourcesClient.cancelExtension).mockRejectedValueOnce(
        new Error("bridge failed"),
      );
      fireEvent.click(cancel);
      expect((await within(dialog).findByRole("alert")).textContent).toMatch(
        /cancel/i,
      );
      fireEvent.click(cancel);
      expect(sourcesClient.cancelExtension).toHaveBeenCalledWith("held");
      expect(sourcesClient.addExtension).not.toHaveBeenCalled();
    } else {
      fireEvent.click(
        within(dialog).getByRole("button", { name: "Add source" }),
      );
      await waitFor(() => expect(onAdded).toHaveBeenCalledOnce());
      expect(sourcesClient.addExtension).toHaveBeenCalledWith("held");
    }
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  },
);

test("a failed approval listener can be retried from the status line", async () => {
  vi.mocked(onExtensionRequest)
    .mockRejectedValueOnce(new Error("listener failed"))
    .mockResolvedValueOnce(() => {});
  render(
    <StatusLineRegion inside>
      <ExtensionRequest onAdded={vi.fn()} />
    </StatusLineRegion>,
  );
  fireEvent.click(await screen.findByRole("button", { name: "Retry" }));
  await waitFor(() => expect(onExtensionRequest).toHaveBeenCalledTimes(2));
});
