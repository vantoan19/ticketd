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
  latest = false,
  sections = [],
}: {
  ticketId?: string;
  headings: HeadingSpec[];
  tops: { current: Record<number, number> };
  latest?: boolean;
  sections?: {
    className: string;
    key: number;
    label: string;
    count?: number;
    hidden?: boolean;
  }[];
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
          {latest && (
            <section
              aria-label="Latest update"
              className="ticket-decision-card"
              data-latest=""
            />
          )}
          <div className="ticket-description">
            {headings.length === 0 && <p>Unheaded ticket description.</p>}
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
          {sections.map((sec) => (
            <section
              key={sec.className}
              className={sec.className}
              hidden={sec.hidden}
            >
              <div data-slot="section-header">
                <h2
                  ref={(el) => {
                    if (!el) return;
                    el.getBoundingClientRect = () => {
                      const top = tops.current[sec.key] ?? 0;
                      return {
                        top,
                        bottom: top + 24,
                        left: 0,
                        right: 500,
                        width: 500,
                        height: sec.hidden ? 0 : 24,
                        x: 0,
                        y: top,
                        toJSON: () => ({}),
                      } as DOMRect;
                    };
                  }}
                >
                  {sec.label}
                  {sec.count !== undefined && (
                    <>
                      {" "}
                      <span>{sec.count}</span>
                    </>
                  )}
                </h2>
              </div>
            </section>
          ))}
        </div>
        <aside className="ticket-detail-rail">
          <TicketOutline column={column} ticketId={ticketId} />
        </aside>
      </div>
    </div>
  );
}

test("indexes the visible update, prose description and landmarks in reading order", async () => {
  const tops = { current: {} };
  const outline = render(<OutlineFixture headings={[]} tops={tops} latest />);
  expect(screen.queryByRole("navigation", { name: "On this page" })).toBeNull();
  outline.rerender(
    <OutlineFixture
      headings={[]}
      tops={tops}
      latest
      sections={[
        { className: "ticket-files", key: -102, label: "Files", hidden: true },
        { className: "evidence-section", key: -101, label: "Evidence" },
      ]}
    />,
  );
  const nav = await screen.findByRole("navigation", { name: "On this page" });
  expect(
    within(within(nav).getByRole("list"))
      .getAllByRole("button")
      .map((button) => button.textContent),
  ).toEqual(["Latest update", "Description", "Evidence"]);
  const toggle = within(nav).getByRole("button", {
    name: "On this page",
    expanded: true,
  });
  fireEvent.click(toggle);
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  expect(within(nav).queryByRole("list")).toBeNull();
  fireEvent.click(toggle);
  fireEvent.click(within(nav).getByRole("button", { name: "Description" }));
  expect(document.activeElement).toBe(
    screen.getByText("Unheaded ticket description.").parentElement,
  );
  expect(
    within(nav).getByRole("button", {
      name: "Description",
      current: "location",
    }),
  ).toBeTruthy();
});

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

  // Top-level sections are visible initially; subheadings are collapsed.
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

test("tracks lower sections from Subtickets through Activity while excluding hidden sections", async () => {
  const tops = {
    current: {
      0: 40,
      40: 200,
      80: 360,
      [-104]: 525,
      [-101]: 600,
      [-102]: 900,
      [-103]: 1200,
    },
  };
  const headings: HeadingSpec[] = [
    { offset: 0, level: 2, text: "Overview" },
    { offset: 40, level: 2, text: "Acceptance criteria" },
    { offset: 80, level: 2, text: "Notes" },
  ];
  const sections = [
    { className: "subtickets", key: -104, label: "Subtickets", count: 8 },
    { className: "evidence-section", key: -101, label: "Evidence", count: 5 },
    {
      className: "ticket-files",
      key: -102,
      label: "Files",
      count: 3,
      hidden: true,
    },
    { className: "activity", key: -103, label: "Activity", count: 4 },
  ];

  render(
    <OutlineFixture headings={headings} tops={tops} sections={sections} />,
  );
  const outline = within(
    screen.getByRole("navigation", { name: "On this page" }),
  );
  const subtickets = outline.getByRole("button", { name: "Subtickets" });
  const evidence = outline.getByRole("button", { name: "Evidence" });
  expect(subtickets.compareDocumentPosition(evidence)).toBe(
    Node.DOCUMENT_POSITION_FOLLOWING,
  );
  fireEvent.click(subtickets);
  expect(document.activeElement).toBe(
    screen.getByRole("heading", { name: /Subtickets/ }),
  );
  expect(outline.queryByRole("button", { name: "Files" })).toBeNull();
  expect(outline.getByRole("button", { name: "Activity" })).toBeTruthy();

  const scroller = screen.getByTestId("detail-scroll");
  tops.current = {
    0: -500,
    40: -320,
    80: -180,
    [-104]: -80,
    [-101]: 40,
    [-102]: 900,
    [-103]: 480,
  };
  fireEvent.wheel(scroller, { deltaY: 600 });
  fireEvent.scroll(scroller);
  await act(async () => {
    await new Promise<void>((resolve) =>
      requestAnimationFrame(() => resolve()),
    );
  });

  await waitFor(() => {
    expect(
      outline.getByRole("button", { name: "Evidence", current: "location" }),
    ).toBeTruthy();
  });

  fireEvent.click(outline.getByRole("button", { name: "Activity" }));
  expect(
    outline.getByRole("button", { name: "Activity", current: "location" }),
  ).toBeTruthy();
  expect(document.activeElement).toBe(
    screen.getByRole("heading", { name: /Activity/ }),
  );
});
