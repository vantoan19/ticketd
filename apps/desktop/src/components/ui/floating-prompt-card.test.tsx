// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { RotateCw } from "lucide-react";
import { useEffect } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { FloatingPromptCard } from "./floating-prompt-card";
import { StatusLineBoundary, StatusLineRegion } from "./status-line";
import { useStatusLine, type StatusLineMessage } from "./use-status-line";

afterEach(cleanup);

it("renders an accessible bottom-right prompt with actions and dismiss callback", () => {
  const onLink = vi.fn();
  const onRestart = vi.fn();
  const onDismiss = vi.fn();
  const { container } = render(
    <FloatingPromptCard
      tone="unread"
      title="Update ready"
      reference="v0.3.0"
      description="Restart whenever you’re ready. Your workspace and drafts stay as they are."
      linkAction={{ label: "What’s new", onClick: onLink }}
      primaryAction={{
        label: "Restart",
        icon: <RotateCw aria-hidden="true" />,
        onClick: onRestart,
      }}
      onDismiss={onDismiss}
    />,
  );

  // Portaled to document.body rather than trapped in the caller's container.
  expect(
    container.querySelector('[data-slot="floating-prompt-card"]'),
  ).toBeNull();

  const card = screen.getByRole("region", { name: "Update ready" });
  expect(
    card.querySelector('[data-slot="status-dot"]')?.getAttribute("data-tone"),
  ).toBe("unread");
  expect(within(card).getByText("Update ready")).toBeTruthy();
  expect(within(card).getByText("v0.3.0")).toBeTruthy();
  expect(
    within(card).getByText(/Your workspace and drafts stay as they are/),
  ).toBeTruthy();

  const footer = card.querySelector('[data-slot="card-footer"]');
  const leading = footer?.querySelector('[data-slot="card-footer-leading"]');
  const trailing = footer?.querySelector('[data-slot="card-footer-trailing"]');
  const link = within(card).getByRole("button", { name: "What’s new" });
  const primary = within(card).getByRole("button", { name: "Restart" });
  expect(leading?.contains(link)).toBe(true);
  expect(trailing?.contains(primary)).toBe(true);
  expect(primary.querySelector("svg")).not.toBeNull();

  fireEvent.click(link);
  fireEvent.click(primary);
  fireEvent.click(within(card).getByRole("button", { name: "Dismiss" }));
  expect(onLink).toHaveBeenCalledTimes(1);
  expect(onRestart).toHaveBeenCalledTimes(1);
  expect(onDismiss).toHaveBeenCalledTimes(1);
});

it("coexists independently with a transient StatusLine without hiding either surface", () => {
  const postRef: { current: (message: StatusLineMessage) => void } = {
    current: () => {},
  };
  function Poster() {
    const { show } = useStatusLine();
    useEffect(() => {
      postRef.current = show;
    }, [show]);
    return null;
  }

  render(
    <StatusLineRegion>
      <Poster />
      <FloatingPromptCard
        tone="unread"
        title="Update ready"
        reference="v0.3.0"
        description="Downloaded and checked."
        primaryAction={{ label: "Restart", onClick: vi.fn() }}
        onDismiss={vi.fn()}
      />
    </StatusLineRegion>,
  );

  act(() => {
    postRef.current({ message: "Moved T-1 to Done", undo: () => {} });
  });

  const status = screen.getByRole("status");
  const prompt = screen.getByRole("region", { name: "Update ready" });
  expect(status.textContent).toContain("Moved T-1 to Done");
  expect(within(prompt).getByRole("button", { name: "Restart" })).toBeTruthy();
  expect(status.contains(prompt)).toBe(false);
  expect(prompt.contains(status)).toBe(false);
});

it("raises a floating status line only when it would overlap the update prompt", () => {
  const promptTop = 500;
  let viewportWidth = 390;
  const rect = vi
    .spyOn(HTMLElement.prototype, "getBoundingClientRect")
    .mockImplementation(function (this: HTMLElement) {
      if (this.matches('[data-slot="floating-prompt-slot"]'))
        return new DOMRect(viewportWidth - 316, promptTop, 300, 120);
      if (this.matches(".ui-status-line-slot"))
        return new DOMRect(90, promptTop + 64, 210, 40);
      if (this.id === "pane") return new DOMRect(8, 0, viewportWidth - 16, 628);
      return new DOMRect();
    });
  const postRef: { current?: (message: StatusLineMessage) => void } = {};
  function Poster() {
    const { show } = useStatusLine();
    useEffect(() => {
      postRef.current = show;
    }, [show]);
    return null;
  }
  try {
    render(
      <StatusLineBoundary>
        <FloatingPromptCard
          tone="unread"
          title="Update ready"
          onDismiss={vi.fn()}
        />
        <main id="pane">
          <StatusLineRegion>
            <Poster />
          </StatusLineRegion>
        </main>
      </StatusLineBoundary>,
    );
    act(() => postRef.current?.({ message: "Moved T-1 to Done" }));
    const status = screen
      .getByRole("status")
      .closest<HTMLElement>(".ui-status-line-slot");
    expect(status?.style.left).toBe("195px");
    expect(status?.style.bottom).toBe(
      `${window.innerHeight - promptTop + 8}px`,
    );

    viewportWidth = 480;
    fireEvent(window, new Event("resize"));
    expect(status?.style.left).toBe("240px");
    expect(status?.style.bottom).toBe(
      `${window.innerHeight - promptTop + 8}px`,
    );

    viewportWidth = 1100;
    fireEvent(window, new Event("resize"));
    expect(status?.style.left).toBe("550px");
    expect(status?.style.bottom).toBe(`${window.innerHeight - 620}px`);
  } finally {
    rect.mockRestore();
  }
});

it("prevents repeated clicks while the primary action is busy", () => {
  const onPrimary = vi.fn();
  render(
    <FloatingPromptCard
      tone="neutral"
      title="Update available"
      reference="v0.3.0"
      description="Download the .deb package to update ticketd."
      primaryAction={{ label: "Downloading…", busy: true, onClick: onPrimary }}
      onDismiss={vi.fn()}
    />,
  );

  const primary = screen.getByRole("button", { name: "Downloading…" });
  expect(primary.getAttribute("aria-busy")).toBe("true");
  expect(primary.getAttribute("aria-disabled")).toBe("true");
  fireEvent.click(primary);
  expect(onPrimary).not.toHaveBeenCalled();
});

it("announces attention prompts as alerts, hides raw diagnostics in Details, and scopes Escape", async () => {
  const onDismiss = vi.fn();
  render(
    <FloatingPromptCard
      tone="attention"
      title="Couldn’t download update"
      reference="v0.3.0"
      description="Automatic download didn’t finish."
      details="checksum mismatch: expected sha256 abc"
      primaryAction={{ label: "Download", onClick: vi.fn() }}
      onDismiss={onDismiss}
    />,
  );

  const card = screen.getByRole("alert", { name: "Couldn’t download update" });
  expect(within(card).queryByText(/checksum mismatch/)).toBeNull();

  fireEvent.click(within(card).getByRole("button", { name: "Details" }));
  const details = await screen.findByRole("dialog", {
    name: "Failure details",
  });
  expect(details.textContent).toContain("checksum mismatch");

  // Escape inside the portaled Details popover closes only the popover.
  fireEvent.keyDown(details, { key: "Escape" });
  expect(onDismiss).not.toHaveBeenCalled();

  // Escape from inside the card itself dismisses it.
  const primary = within(card).getByRole("button", { name: "Download" });
  fireEvent.keyDown(primary, { key: "Escape" });
  expect(onDismiss).toHaveBeenCalledTimes(1);
});
