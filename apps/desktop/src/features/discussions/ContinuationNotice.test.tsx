// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { discussionHistory } from "@/lib/api/discussion-history";
import { ContinuationNotice } from "./ContinuationNotice";

vi.mock("@/lib/api/discussion-history", () => ({ discussionHistory: vi.fn() }));

afterEach(cleanup);

const show = () =>
  render(<ContinuationNotice discussionId="d1" reloadKey="1" />);

describe("ContinuationNotice", () => {
  it("says a reply's Chat is on another computer and what asking again does", async () => {
    vi.mocked(discussionHistory).mockResolvedValue("not_on_this_computer");
    show();

    expect(
      await screen.findByText(/isn't on this computer.*starts a new Chat/),
    ).toBeTruthy();
  });

  it("says a restored Chat is not continued", async () => {
    vi.mocked(discussionHistory).mockResolvedValue("restored");
    show();

    expect(await screen.findByText(/came back from a backup/)).toBeTruthy();
  });

  it("is silent when the Chat is here", async () => {
    vi.mocked(discussionHistory).mockResolvedValue("here");
    const { container } = show();

    await vi.waitFor(() => expect(discussionHistory).toHaveBeenCalled());
    expect(container.textContent).toBe("");
  });
});
