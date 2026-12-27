// @vitest-environment jsdom
import { act, fireEvent, render, screen } from "@testing-library/react";
import { m } from "motion/react";
import { useState } from "react";
import { flushSync } from "react-dom";
import { expect, it } from "vitest";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useMenuParts } from "@/components/ui/menu-parts";
import { MotionProvider, Presence } from "@/components/ui/motion";
import { arrival, departure, rowTokens } from "@/components/ui/row-motion";
import { ReferenceRow } from "@/features/tickets/ReferenceRow";
import { read, useRead, Visibility } from "@/lib/workspace-reads";
import { fakeChangeSignal } from "@/lib/workspace-reads/fake-signal";
import { TestReads } from "@/lib/workspace-reads/testing";
import { frames } from "@/test/motion-clock";
import { EXIT_MS, motionTestbed, SETTLED_MS } from "@/test/motion-testbed";
import { Kept, WhileShown } from "./Kept";

const testbed = motionTestbed();

function keptPage(asLeft = false) {
  const draws: string[] = [];
  function Page({ shown }: { shown: boolean }) {
    draws.push(shown ? "shown" : "hidden");
    return null;
  }
  const view = (shown: boolean, inUse = false) => (
    <Kept shown={shown} inUse={inUse} asLeft={asLeft}>
      <Page shown={shown} />
    </Kept>
  );
  const { rerender } = render(view(true));
  draws.length = 0;
  return {
    draws,
    show: (shown: boolean, inUse?: boolean) => rerender(view(shown, inUse)),
  };
}

it("tells a page once that it was hidden, then leaves it alone", () => {
  const { draws, show } = keptPage();
  show(false);
  show(false);
  show(false);
  expect(draws).toEqual(["hidden"]);
  show(true);
  expect(draws).toEqual(["hidden", "shown"]);
});

it("says nothing about a page that is shown again at once", () => {
  const { draws, show } = keptPage();
  act(() => {
    flushSync(() => show(false));
    expect(draws).toEqual([]);
    flushSync(() => show(true));
  });
  expect(draws).toEqual(["shown"]);
});

it("shows a page as it was left before it draws again", () => {
  const { draws, show } = keptPage(true);
  show(false);
  act(() => {
    flushSync(() => show(true));
    expect(draws).toEqual(["hidden"]);
  });
  expect(draws).toEqual(["hidden", "shown"]);
});

it("brings back what only a page on show runs in the page's first frame", () => {
  const view = (shown: boolean) => (
    <Kept shown={shown} asLeft>
      <WhileShown>playing</WhileShown>
    </Kept>
  );
  const { container, rerender } = render(view(true));
  rerender(view(false));
  expect(container.textContent).toBe("");
  act(() => {
    flushSync(() => rerender(view(true)));
    expect(container.textContent).toBe("playing");
  });
});

it("passes on every change to a hidden page in use, and the end of that use", () => {
  const { draws, show } = keptPage();
  show(false, true);
  show(false, true);
  expect(draws).toEqual(["hidden", "hidden"]);
  show(false);
  expect(draws).toEqual(["hidden", "hidden", "hidden"]);
  show(false);
  expect(draws).toHaveLength(3);
});

it("retains DOM state and unsaved text while hidden, skips re-renders, and updates on return", () => {
  const draws: string[] = [];
  function DraftPage({ note }: { note: string }) {
    draws.push(note);
    const [draft, setDraft] = useState("");
    return (
      <div>
        <span data-testid="note">{note}</span>
        <input
          aria-label="Unsaved note"
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
        />
      </div>
    );
  }
  const view = (shown: boolean, note: string) => (
    <div hidden={!shown}>
      <Kept shown={shown}>
        <DraftPage note={note} />
      </Kept>
    </div>
  );
  const { rerender } = render(view(true, "v1"));
  const input = screen.getByLabelText<HTMLInputElement>("Unsaved note");
  fireEvent.change(input, { target: { value: "unsaved work" } });
  expect(input.value).toBe("unsaved work");

  draws.length = 0;
  rerender(view(false, "v2"));
  rerender(view(false, "v3"));
  rerender(view(false, "v4"));
  // Told once that it hid, then frozen through further hidden updates.
  expect(draws).toEqual(["v2"]);
  expect(screen.getByTestId("note").textContent).toBe("v2");

  rerender(view(true, "v5"));
  expect(draws).toEqual(["v2", "v5"]);
  expect(screen.getByTestId("note").textContent).toBe("v5");
  expect(screen.getByLabelText<HTMLInputElement>("Unsaved note")).toBe(input);
  expect(input.value).toBe("unsaved work");
});

function SampleContextRows() {
  const { Item } = useMenuParts();
  return <Item>Archive row</Item>;
}

it("closes an open row ContextMenu and DropdownMenu immediately when the kept page hides", () => {
  const view = (shown: boolean) => (
    <div hidden={!shown}>
      <Kept shown={shown}>
        <div>
          <ContextMenuTarget
            label="Row actions"
            menu={() => <SampleContextRows />}
          >
            <button type="button">Row item</button>
          </ContextMenuTarget>
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <button type="button">More actions</button>
            </DropdownMenuTrigger>
            <DropdownMenuContent>
              <DropdownMenuItem>Edit row</DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        </div>
      </Kept>
    </div>
  );
  const { rerender } = render(view(true));

  // Open right-click row menu, then hide the kept page programmatically.
  fireEvent.contextMenu(screen.getByRole("button", { name: "Row item" }));
  expect(screen.getByRole("menu", { name: "Row actions" })).toBeTruthy();
  rerender(view(false));
  expect(screen.queryByRole("menu")).toBeNull();

  // Return, open "..." dropdown menu, then hide again.
  rerender(view(true));
  fireEvent.pointerDown(screen.getByRole("button", { name: "More actions" }), {
    button: 0,
    ctrlKey: false,
  });
  expect(screen.getByRole("menu")).toBeTruthy();
  rerender(view(false));
  expect(screen.queryByRole("menu")).toBeNull();
});

it("settles a Project removed while its kept page was hidden with zero exit motion on return, without remounting survivors", async () => {
  function ProjectRows({ items }: { items: string[] }) {
    const tokens = rowTokens();
    return (
      <ul>
        <Presence initial={false}>
          {items.map((name) => (
            <m.li
              key={name}
              {...arrival(0, { space: true }, tokens)}
              {...departure({ space: true }, tokens)}
            >
              {name}
            </m.li>
          ))}
        </Presence>
      </ul>
    );
  }
  const view = (shown: boolean, items: string[]) => (
    <MotionProvider>
      <div hidden={!shown}>
        <Kept shown={shown}>
          <ProjectRows items={items} />
        </Kept>
      </div>
    </MotionProvider>
  );

  const { rerender } = render(view(true, ["Alpha", "Beta", "Gamma"]));
  await frames();
  await testbed.advance(SETTLED_MS);
  const alphaNode = screen.getByText("Alpha");

  // Hide the page, remove Beta while hidden, then return.
  rerender(view(false, ["Alpha", "Beta", "Gamma"]));
  rerender(view(false, ["Alpha", "Gamma"]));
  rerender(view(true, ["Alpha", "Gamma"]));
  await frames();

  // Beta must be gone immediately with zero exit motion; Alpha must not have remounted.
  expect(screen.queryByText("Beta")).toBeNull();
  expect(screen.getByText("Alpha")).toBe(alphaNode);

  // Removing Gamma while the page IS shown still plays the full exit motion.
  rerender(view(true, ["Alpha"]));
  await frames();
  expect(screen.queryByText("Gamma")).not.toBeNull();
  await testbed.advance(EXIT_MS - 10);
  expect(screen.queryByText("Gamma")).not.toBeNull();
  await testbed.advance(20);
  expect(screen.queryByText("Gamma")).toBeNull();
});

it("settles a linked record removed while its kept page was hidden with zero exit motion on return", async () => {
  function LinkedList({
    rows,
  }: {
    rows: { reference: string; title: string }[];
  }) {
    const order = rows.map((row) => row.reference).join(",");
    return (
      <ul className="reference-rows">
        <Presence initial={false} mode="popLayout">
          {rows.map((row) => (
            <ReferenceRow
              key={row.reference}
              reference={row.reference}
              title={row.title}
              status="Todo"
              caption="Todo"
              density="list"
              animated
              layoutDependency={order}
              onOpen={() => {}}
            />
          ))}
        </Presence>
      </ul>
    );
  }
  const both = [
    { reference: "T-1", title: "Kept ticket" },
    { reference: "T-2", title: "Unlinked ticket" },
  ];
  const one = [both[0]!];
  const view = (
    shown: boolean,
    rows: { reference: string; title: string }[],
  ) => (
    <MotionProvider>
      <div hidden={!shown}>
        <Kept shown={shown}>
          <LinkedList rows={rows} />
        </Kept>
      </div>
    </MotionProvider>
  );

  const { rerender } = render(view(true, both));
  await frames();
  await testbed.advance(SETTLED_MS);
  const keptButton = screen.getByRole("button", { name: "Kept ticket" });

  // Hide, unlink T-2 while hidden, then return.
  rerender(view(false, both));
  rerender(view(false, one));
  rerender(view(true, one));
  await frames();

  // T-2 is already gone on return (no exit motion); T-1 kept its DOM node.
  expect(screen.queryByText("Unlinked ticket")).toBeNull();
  expect(screen.getByRole("button", { name: "Kept ticket" })).toBe(keptButton);
});

it("settles a linked record removed asynchronously by a paused read on return with zero exit motion, then animates later removals", async () => {
  type LinkedRow = { reference: string; title: string };
  const initial: LinkedRow[] = [
    { reference: "T-1", title: "Kept ticket" },
    { reference: "T-2", title: "Unlinked while hidden" },
    { reference: "T-3", title: "Unlinked while shown" },
  ];
  let current: LinkedRow[] = initial;
  const linkedRowsRead = read({
    key: "kept-async-linked-rows",
    call: async () => current,
    failure: "load linked rows",
  });
  function AsyncLinkedList() {
    const { value: rows = [] } = useRead(linkedRowsRead, null);
    const order = rows.map((row) => row.reference).join(",");
    return (
      <ul className="reference-rows">
        <Presence initial={false} mode="popLayout">
          {rows.map((row) => (
            <ReferenceRow
              key={row.reference}
              reference={row.reference}
              title={row.title}
              status="Todo"
              caption="Todo"
              density="list"
              animated
              layoutDependency={order}
              onOpen={() => {}}
            />
          ))}
        </Presence>
      </ul>
    );
  }
  const signal = fakeChangeSignal();
  const view = (shown: boolean) => (
    <TestReads signal={signal}>
      <MotionProvider>
        <div hidden={!shown}>
          <Visibility hidden={!shown}>
            <Kept shown={shown}>
              <AsyncLinkedList />
            </Kept>
          </Visibility>
        </div>
      </MotionProvider>
    </TestReads>
  );

  const { rerender } = render(view(true));
  await screen.findByText("Unlinked while hidden");
  await frames();
  await testbed.advance(SETTLED_MS);
  const keptButton = screen.getByRole("button", { name: "Kept ticket" });

  // Hide the page, unlink T-2 via an outside change while hidden (paused by Visibility), then return.
  rerender(view(false));
  current = [initial[0]!, initial[2]!];
  await act(async () => signal.change());
  rerender(view(true));
  // Flush the async read that resumes on return (before animation frames advance exit motion).
  await act(async () => {});
  await frames();

  // T-2 must be gone immediately with zero exit motion; T-1 kept its DOM node.
  expect(screen.queryByText("Unlinked while hidden")).toBeNull();
  expect(screen.getByRole("button", { name: "Kept ticket" })).toBe(keptButton);

  // Removing T-3 afterwards while the page IS shown still plays the full exit motion.
  current = [initial[0]!];
  await act(async () => signal.change());
  await frames();
  expect(screen.queryByText("Unlinked while shown")).not.toBeNull();
  await testbed.advance(EXIT_MS - 10);
  expect(screen.queryByText("Unlinked while shown")).not.toBeNull();
  await testbed.advance(20);
  expect(screen.queryByText("Unlinked while shown")).toBeNull();
});

it("settles a linked record removed by a slow read that finishes more than 10 frames after return", async () => {
  type LinkedRow = { reference: string; title: string };
  const initial: LinkedRow[] = [
    { reference: "T-1", title: "Kept ticket" },
    { reference: "T-2", title: "Slowly unlinked" },
    { reference: "T-3", title: "Unlinked while shown" },
  ];
  let current: LinkedRow[] = initial;
  let releaseReturn: (() => void) | null = null;
  let holdNext = false;
  const slowLinkedRead = read({
    key: "kept-slow-linked-rows",
    call: async () => {
      if (holdNext) {
        holdNext = false;
        await new Promise<void>((resolve) => {
          releaseReturn = resolve;
        });
      }
      return current;
    },
    failure: "load linked rows",
  });
  function SlowLinkedList() {
    const { value: rows = [] } = useRead(slowLinkedRead, null);
    const order = rows.map((row) => row.reference).join(",");
    return (
      <ul className="reference-rows">
        <Presence initial={false} mode="popLayout">
          {rows.map((row) => (
            <ReferenceRow
              key={row.reference}
              reference={row.reference}
              title={row.title}
              status="Todo"
              caption="Todo"
              density="list"
              animated
              layoutDependency={order}
              onOpen={() => {}}
            />
          ))}
        </Presence>
      </ul>
    );
  }
  const signal = fakeChangeSignal();
  const view = (shown: boolean) => (
    <TestReads signal={signal}>
      <MotionProvider>
        <div hidden={!shown}>
          <Visibility hidden={!shown}>
            <Kept shown={shown}>
              <SlowLinkedList />
            </Kept>
          </Visibility>
        </div>
      </MotionProvider>
    </TestReads>
  );

  const { rerender } = render(view(true));
  await screen.findByText("Slowly unlinked");
  await frames();
  await testbed.advance(SETTLED_MS);

  // Hide, mark outside change with slow read, return, and let 10 frames pass before it resolves.
  rerender(view(false));
  holdNext = true;
  current = [initial[0]!, initial[2]!];
  await act(async () => signal.change());
  rerender(view(true));
  for (let i = 0; i < 10; i += 1) await frames();
  expect(releaseReturn).not.toBeNull();
  expect(screen.queryByText("Slowly unlinked")).not.toBeNull();

  await act(async () => {
    releaseReturn?.();
    await Promise.resolve();
  });
  await frames();
  expect(screen.queryByText("Slowly unlinked")).toBeNull();

  // Removing T-3 afterwards while the page IS shown still plays the full exit motion.
  current = [initial[0]!];
  await act(async () => signal.change());
  await frames();
  expect(screen.queryByText("Unlinked while shown")).not.toBeNull();
  await testbed.advance(EXIT_MS - 10);
  expect(screen.queryByText("Unlinked while shown")).not.toBeNull();
  await testbed.advance(20);
  expect(screen.queryByText("Unlinked while shown")).toBeNull();
});
