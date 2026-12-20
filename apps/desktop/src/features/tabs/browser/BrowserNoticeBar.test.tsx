// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { TooltipProvider } from "@/components/ui/tooltip";
import { BrowserNoticeBar, type BrowserNotice } from "./BrowserNoticeBar";
import { permissionEventToNotice } from "./browser-helpers";

vi.mock("@tauri-apps/plugin-opener", () => ({
  revealItemInDir: vi.fn(),
}));

function renderBar(
  notice: BrowserNotice | null,
  overrides: Partial<React.ComponentProps<typeof BrowserNoticeBar>> = {},
) {
  const onDismiss = overrides.onDismiss ?? vi.fn();
  const onOpenExternal = overrides.onOpenExternal ?? vi.fn();
  const onOpenBlockedPopup = overrides.onOpenBlockedPopup ?? vi.fn();
  const revealDownload = overrides.revealDownload ?? vi.fn();

  const result = render(
    <TooltipProvider>
      <BrowserNoticeBar
        notice={notice}
        onDismiss={onDismiss}
        onOpenExternal={onOpenExternal}
        onOpenBlockedPopup={onOpenBlockedPopup}
        revealDownload={revealDownload}
        {...overrides}
      />
    </TooltipProvider>,
  );

  return {
    ...result,
    onDismiss,
    onOpenExternal,
    onOpenBlockedPopup,
    revealDownload,
  };
}

describe("BrowserNoticeBar", () => {
  afterEach(() => {
    cleanup();
  });

  it("renders nothing when notice is null", () => {
    const { container } = renderBar(null);
    expect(container.querySelector('[data-slot="browser-notice"]')).toBeNull();
  });

  it("renders completed download notice with Show in Finder on macOS and Show in Explorer on Windows", () => {
    const notice: BrowserNotice = {
      kind: "download",
      filename: "report.csv",
      path: "/Users/tester/Downloads/report.csv",
      status: "completed",
    };

    const mac = renderBar(notice, { isWindows: false });
    expect(screen.getByText("Downloaded report.csv")).toBeTruthy();
    const revealButton = screen.getByRole("button", { name: "Show in Finder" });
    fireEvent.click(revealButton);
    expect(mac.revealDownload).toHaveBeenCalledWith(
      "/Users/tester/Downloads/report.csv",
    );

    fireEvent.click(screen.getByRole("button", { name: "Dismiss notice" }));
    expect(mac.onDismiss).toHaveBeenCalledTimes(1);
    mac.unmount();

    renderBar(notice, { isWindows: true });
    expect(
      screen.getByRole("button", { name: "Show in Explorer" }),
    ).toBeTruthy();
  });

  it("omits reveal button while a download is in progress or failed", () => {
    const inProgress = renderBar({
      kind: "download",
      filename: "archive.zip",
      path: "/Users/tester/Downloads/archive.zip",
      status: "in-progress",
    });
    expect(screen.getByText("Downloading archive.zip…")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Show in/ })).toBeNull();
    inProgress.unmount();

    renderBar({
      kind: "download",
      filename: "archive.zip",
      path: "/Users/tester/Downloads/archive.zip",
      status: "failed",
    });
    expect(screen.getByRole("alert").textContent).toContain(
      "Couldn’t download archive.zip",
    );
  });

  it("renders denied camera, microphone, and location notices with Open in your browser action", () => {
    const cases = [
      { permission: "camera" as const, expected: "Camera blocked in ticketd" },
      {
        permission: "microphone" as const,
        expected: "Microphone blocked in ticketd",
      },
      {
        permission: "geolocation" as const,
        expected: "Location blocked in ticketd",
      },
    ];

    for (const { permission, expected } of cases) {
      const view = renderBar({
        kind: "permission-denied",
        permission,
        url: "https://huddle.example.com/standup",
      });
      expect(screen.getByText(expected)).toBeTruthy();
      fireEvent.click(
        screen.getByRole("button", { name: "Open in your browser" }),
      );
      expect(view.onOpenExternal).toHaveBeenCalledWith(
        "https://huddle.example.com/standup",
      );
      view.unmount();
    }
  });

  it("silently ignores notifications and non-external permission denials", () => {
    expect(
      permissionEventToNotice({
        permission: "notifications",
        offerExternal: false,
        url: "https://app.example.com",
      }),
    ).toBeNull();
    expect(
      permissionEventToNotice({
        permission: "notifications",
        offerExternal: true,
        url: "https://app.example.com",
      }),
    ).toBeNull();
    expect(
      permissionEventToNotice({
        permission: "camera",
        offerExternal: false,
        url: "https://app.example.com",
      }),
    ).toBeNull();
    expect(
      permissionEventToNotice({
        permission: "camera",
        offerExternal: true,
        url: "https://app.example.com",
      }),
    ).toEqual({
      kind: "permission-denied",
      permission: "camera",
      url: "https://app.example.com",
    });
  });

  it("renders blocked pop-up notice with host and one-time Open in a tab action", () => {
    const view = renderBar({
      kind: "popup-blocked",
      url: "https://pay.example.com/checkout?token=123",
    });

    expect(screen.getByText(/Pop-up blocked/)).toBeTruthy();
    expect(screen.getByText(/pay\.example\.com/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Open in a tab" }));
    expect(view.onOpenBlockedPopup).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Dismiss notice" }));
    expect(view.onDismiss).toHaveBeenCalledTimes(1);
  });

  it("omits the separator when a blocked pop-up URL has no host", () => {
    renderBar({
      kind: "popup-blocked",
      url: "",
    });

    const notice = screen.getByRole("status");
    expect(notice.textContent).toContain("Pop-up blocked");
    expect(notice.textContent).not.toContain("·");
  });
});
