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
import { afterEach, expect, test } from "vitest";
import { useRef } from "react";
import { TICKET_DESCRIPTION_REVEAL } from "./description-navigation";
import { TicketOutline } from "./TicketOutline";

afterEach(cleanup);

type HeadingSpec = {
  offset: number;
  level: 2 | 3;
  text: string;
  hidden?: boolean;
};

function OutlineFixture({
  ticketId = "t-1",
  headings,
  tops,
}: {
  ticketId?: string;
  headings: HeadingSpec[];
  tops: { current: Record<number, number> };
}) {
  const column = useRef<HTMLDivElement>(null);
  return (
    <div
      className="detail-scroll"
      data-testid="detail-scroll"
      ref={(node) => {
        if (!node) return;
        node.getBoundingClientRect = () =>
          ({
            top: 0,
            bottom: 600,
            left: 0,
            right: 900,
            width: 900,
            height: 600,
            x: 0,
            y: 0,
            toJSON: () => ({}),
          }) as DOMRect;
      }}
    >
      <div className="detail-content">
        <div className="detail-document" ref={column}>
          <div className="ticket-description">
            {headings.map((h) => {
              const Tag = `h${h.level}` as const;
              return (
                <div key={h.offset} hidden={h.hidden}>
                  <Tag
                    data-heading-offset={h.offset}
                    ref={(el) => {
                      if (!el) return;
                      el.getBoundingClientRect = () => {
                        const top = tops.current[h.offset] ?? 0;
                        return {
                          top,
                          bottom: top + 24,
                          left: 0,
                          right: 500,
                          width: 500,
                          height: h.hidden ? 0 : 24,
                          x: 0,
                          y: top,
                          toJSON: () => ({}),
                        } as DOMRect;
                      };
                    }}
                  >
                    {h.text}
                  </Tag>
                </div>
              );
            })}
          </div>
        </div>
        <aside className="ticket-detail-rail">
          <TicketOutline column={column} ticketId={ticketId} />
        </aside>
      </div>
    </div>
  );
}

test("defaults On this page to top-level sections with +N subheadings disclosure and maps active subheading to parent when collapsed", async () => {
  const tops = {
    current: {
      0: 40,
      40: 260,
      90: 420,
      140: 620,
    },
  };
  const headings: HeadingSpec[] = [
    { offset: 0, level: 2, text: "Overview" },
    { offset: 40, level: 3, text: "Lease locking" },
    { offset: 90, level: 3, text: "Compatibility" },
    { offset: 140, level: 2, text: "Acceptance criteria" },
  ];

  render(<OutlineFixture headings={headings} tops={tops} />);

  const nav = screen.getByRole("navigation", { name: "On this page" });
  const outline = within(nav);

  // Heading count + top-level sections visible initially; subheadings collapsed.
  expect(nav.querySelector(".ticket-outline-count")?.textContent).toBe("4");
  expect(
    outline.getByRole("button", { name: "Overview", current: "location" }),
  ).toBeTruthy();
  expect(
    outline.getByRole("button", { name: "Acceptance criteria" }),
  ).toBeTruthy();
  expect(outline.queryByRole("button", { name: "Lease locking" })).toBeNull();
  expect(outline.queryByRole("button", { name: "Compatibility" })).toBeNull();

  const toggle = outline.getByRole("button", { name: "+2 subheadings" });
  expect(toggle.getAttribute("aria-expanded")).toBe("false");

  // Scroll into subheading while collapsed: active parent top-level Overview stays highlighted.
  const scroller = screen.getByTestId("detail-scroll");
  tops.current = { 0: -180, 40: 50, 90: 240, 140: 520 };
  fireEvent.scroll(scroller);
  await act(async () => {
    await new Promise<void>((resolve) =>
      requestAnimationFrame(() => resolve()),
    );
  });

  await waitFor(() => {
    expect(
      outline.getByRole("button", { name: "Overview", current: "location" }),
    ).toBeTruthy();
  });

  // Expand subheadings -> active subheading Lease locking becomes highlighted directly.
  fireEvent.click(toggle);
  expect(
    outline
      .getByRole("button", { name: "Hide subheadings" })
      .getAttribute("aria-expanded"),
  ).toBe("true");
  expect(
    outline.getByRole("button", { name: "Lease locking", current: "location" }),
  ).toBeTruthy();
  expect(outline.getByRole("button", { name: "Compatibility" })).toBeTruthy();

  // Scroll down further -> Acceptance criteria becomes active.
  tops.current = { 0: -520, 40: -290, 90: -140, 140: 60 };
  fireEvent.scroll(scroller);

  await waitFor(() => {
    expect(
      outline.getByRole("button", {
        name: "Acceptance criteria",
        current: "location",
      }),
    ).toBeTruthy();
  });

  // Collapse subheadings again -> hides subheadings cleanly.
  fireEvent.click(outline.getByRole("button", { name: "Hide subheadings" }));
  expect(outline.queryByRole("button", { name: "Lease locking" })).toBeNull();
  expect(outline.getByRole("button", { name: "+2 subheadings" })).toBeTruthy();
});

test("clicking an outline section dispatches reveal and releases lock on subsequent scroll", async () => {
  const revealed: unknown[] = [];
  const onReveal = (event: Event) => {
    revealed.push((event as CustomEvent).detail);
  };
  window.addEventListener(TICKET_DESCRIPTION_REVEAL, onReveal);

  const tops = { current: { 0: 40, 40: 320, 90: 620 } };
  const headings: HeadingSpec[] = [
    { offset: 0, level: 2, text: "Goal" },
    { offset: 40, level: 2, text: "Plan" },
    { offset: 90, level: 2, text: "Verification" },
  ];

  try {
    render(<OutlineFixture ticketId="t-7" headings={headings} tops={tops} />);
    const outline = within(
      screen.getByRole("navigation", { name: "On this page" }),
    );
    expect(outline.queryByRole("button", { name: /subheading/i })).toBeNull();

    fireEvent.click(outline.getByRole("button", { name: "Verification" }));
    expect(revealed).toEqual([
      { ticketId: "t-7", target: { headingOffset: 90 } },
    ]);
    expect(
      outline.getByRole("button", {
        name: "Verification",
        current: "location",
      }),
    ).toBeTruthy();

    // User scrolls back to Plan with wheel -> Scroll-Spy takes over cleanly.
    const scroller = screen.getByTestId("detail-scroll");
    tops.current = { 0: -260, 40: 60, 90: 420 };
    act(() => {
      fireEvent.wheel(scroller);
      fireEvent.scroll(scroller);
    });
    await waitFor(() => {
      expect(
        outline.getByRole("button", { name: "Plan", current: "location" }),
      ).toBeTruthy();
    });
  } finally {
    window.removeEventListener(TICKET_DESCRIPTION_REVEAL, onReveal);
  }
});

test("omits On this page when fewer than 3 headings exist", () => {
  const tops = { current: { 0: 40, 40: 200 } };
  render(
    <OutlineFixture
      headings={[
        { offset: 0, level: 2, text: "Goal" },
        { offset: 40, level: 2, text: "Plan" },
      ]}
      tops={tops}
    />,
  );
  expect(screen.queryByRole("navigation", { name: "On this page" })).toBeNull();
});
