// @vitest-environment jsdom
import { act, renderHook } from "@testing-library/react";
import { expect, test } from "vitest";
import type { TicketsPlace } from "@/features/tickets/tickets-place";
import { ALL_TICKETS } from "@/features/tickets/tickets-place";
import { useNavigation, WORKSPACE_GRAPH } from "./navigation";

const setup = () => renderHook(() => useNavigation());

test("starts on All tickets with no graph and no way back", () => {
  const { result } = setup();
  expect(result.current.place).toEqual({
    view: "tickets",
    graphOrigin: null,
    key: ALL_TICKETS,
    record: null,
  });
  expect(result.current.wayBack).toBeNull();
});

test("going to a destination shows it and closes any open graph", () => {
  const { result } = setup();
  act(() => result.current.openGraph("T-KQ1"));
  expect(result.current.place).toMatchObject({
    view: "tickets",
    graphOrigin: "T-KQ1",
  });
  expect(result.current.graph.local).toBe("T-KQ1");

  act(() => result.current.goTo("chats"));
  expect(result.current.place).toMatchObject({
    view: "chats",
    graphOrigin: null,
  });
  expect(result.current.graph).toMatchObject({
    local: null,
    workspaceOpen: false,
  });
});

test("going to a destination can leave the graph state alone", () => {
  const { result } = setup();
  act(() => result.current.openGraph(WORKSPACE_GRAPH));
  act(() => result.current.goTo("chats", { graph: "leave" }));
  expect(result.current.place).toMatchObject({
    view: "chats",
    graphOrigin: WORKSPACE_GRAPH,
  });
});

test("a graph hidden by a jump stays mounted and can be shown again", () => {
  const { result } = setup();
  act(() => result.current.openGraph(WORKSPACE_GRAPH));
  act(() => result.current.openGraph("T-KQ1"));
  act(() =>
    result.current.keepGraph(() => {
      result.current.showGraph(null);
      result.current.goTo("tickets");
    }),
  );
  expect(result.current.place.graphOrigin).toBeNull();
  expect(result.current.graph.local).toBe("T-KQ1");

  act(() => result.current.showGraph("T-KQ1"));
  expect(result.current.place.graphOrigin).toBe("T-KQ1");
});

test("the workspace graph stays mounted after it closes", () => {
  const { result } = setup();
  act(() => result.current.openGraph(WORKSPACE_GRAPH));
  expect(result.current.graph).toMatchObject({
    workspaceOpen: true,
    workspaceMounted: true,
    local: null,
  });
  act(() => result.current.closeGraph("workspace"));
  expect(result.current.place.graphOrigin).toBeNull();
  expect(result.current.graph).toMatchObject({
    workspaceOpen: false,
    workspaceMounted: true,
  });
});

test("focusing a node from the workspace graph keeps the workspace graph open", () => {
  const { result } = setup();
  act(() => result.current.openGraph(WORKSPACE_GRAPH));
  act(() => result.current.showGraph("T-KQ1"));
  expect(result.current.graph).toMatchObject({
    local: "T-KQ1",
    workspaceOpen: true,
  });
  act(() => result.current.closeGraph("local"));
  expect(result.current.graph.local).toBeNull();
  expect(result.current.graph.workspaceOpen).toBe(true);
});

test("Settings names the destination it came from and Back returns there", () => {
  const { result } = setup();
  act(() => result.current.goTo("attachments"));
  act(() => result.current.goTo("settings"));
  expect(result.current.wayBack).toEqual({
    to: "attachments",
    name: "Files",
    label: null,
    preferReturnCrumb: false,
  });

  act(() => result.current.back());
  expect(result.current.place.view).toBe("attachments");
  expect(result.current.wayBack).toBeNull();
});

test("moving within Settings keeps the destination it came from", () => {
  const { result } = setup();
  act(() => result.current.goTo("inbox"));
  act(() => result.current.goTo("settings"));
  act(() => result.current.goTo("settings"));
  expect(result.current.wayBack?.to).toBe("inbox");
});

test("a record opened from a view returns to it with the label it gave", () => {
  const { result } = setup();
  act(() => result.current.goTo("plans"));
  act(() =>
    result.current.openRecord("documents", {
      origin: { label: "Back to Plan", preferReturnCrumb: true },
    }),
  );
  expect(result.current.place.view).toBe("documents");
  expect(result.current.wayBack).toEqual({
    to: "plans",
    name: "Plans",
    label: "Back to Plan",
    preferReturnCrumb: true,
  });

  act(() => result.current.back());
  expect(result.current.place.view).toBe("plans");
  act(() => result.current.goTo("documents"));
  expect(result.current.wayBack).toBeNull();
});

test("opening a record from the destination it opens in adds no way back", () => {
  const { result } = setup();
  act(() => result.current.goTo("documents"));
  act(() =>
    result.current.openRecord("documents", {
      origin: { label: null, preferReturnCrumb: false },
    }),
  );
  expect(result.current.wayBack).toBeNull();
});

test("a record can be opened with no way back to keep", () => {
  const { result } = setup();
  act(() => result.current.goTo("chats"));
  act(() => result.current.openRecord("tickets"));
  expect(result.current.place.view).toBe("tickets");
  expect(result.current.wayBack).toBeNull();
});

test("following a link ends the return trip", () => {
  const { result } = setup();
  act(() =>
    result.current.openRecord("documents", {
      origin: { label: null, preferReturnCrumb: false },
    }),
  );
  act(() => result.current.clearWayBack());
  expect(result.current.wayBack).toBeNull();
});

test("Settings and Documents each keep their own way back", () => {
  const { result } = setup();
  act(() =>
    result.current.openRecord("documents", {
      origin: { label: null, preferReturnCrumb: false },
    }),
  );
  act(() => result.current.goTo("settings"));
  expect(result.current.wayBack?.to).toBe("documents");
  act(() => result.current.back());
  expect(result.current.wayBack?.to).toBe("tickets");
});

test("Back and Forward do nothing without a step to move to", () => {
  const { result } = setup();
  act(() => result.current.back());
  act(() => result.current.forward());
  expect(result.current.place.view).toBe("tickets");
});

const ticketsPlace = (selected: string | null): TicketsPlace => ({
  filters: {
    query: "",
    plan: "",
    status: "",
    availability: "",
    tags: "bug",
    tagGroups: [],
    family: "",
    source: "all",
  },
  selected,
  expanded: false,
  scroll: 120,
});

test("a destination's place is remembered under its key and read back", () => {
  const { result } = setup();
  expect(result.current.places.recall("tickets", "project:p1")).toBeUndefined();

  act(() =>
    result.current.places.remember(
      "tickets",
      "project:p1",
      ticketsPlace("T-1"),
    ),
  );
  act(() => result.current.goTo("inbox"));
  expect(result.current.places.recall("tickets", "project:p1")).toEqual(
    ticketsPlace("T-1"),
  );
});

test("each key keeps its own place", () => {
  const { result } = setup();
  act(() => {
    result.current.places.remember("tickets", "all", ticketsPlace("T-1"));
    result.current.places.remember(
      "tickets",
      "project:p1",
      ticketsPlace("T-2"),
    );
  });
  expect(result.current.places.recall("tickets", "all")?.selected).toBe("T-1");
  expect(result.current.places.recall("tickets", "project:p1")?.selected).toBe(
    "T-2",
  );
});

test("a place can be forgotten", () => {
  const { result } = setup();
  act(() =>
    result.current.places.remember("tickets", "all", ticketsPlace("T-1")),
  );
  act(() => result.current.places.forget("tickets", "all"));
  expect(result.current.places.recall("tickets", "all")).toBeUndefined();
});

test("places stay in memory: nothing is saved", () => {
  const { result } = setup();
  act(() =>
    result.current.places.remember("tickets", "all", ticketsPlace("T-1")),
  );
  expect(localStorage.length).toBe(0);
  expect(sessionStorage.length).toBe(0);
});

const TRASH = "trash:all:";

test("a jump names the place it replaced, until the next step", () => {
  const { result } = setup();
  act(() => result.current.goTo("tickets", { key: TRASH }));
  act(() =>
    result.current.openRecord("tickets", {
      key: ALL_TICKETS,
      record: "T-1",
      from: "Trash",
    }),
  );
  expect(result.current.wayBack).toEqual({
    to: "tickets",
    name: "Trash",
    label: null,
    preferReturnCrumb: false,
  });

  // Walking the list is not a step: Back would still go to Trash.
  act(() => result.current.walk("T-2"));
  expect(result.current.wayBack?.name).toBe("Trash");

  act(() => result.current.goTo("chats"));
  expect(result.current.wayBack).toBeNull();

  act(() => result.current.back());
  act(() => result.current.back());
  expect(result.current.place).toMatchObject({ key: TRASH, record: null });
  expect(result.current.wayBack).toBeNull();
});

test("opening a record in the place you are in names no way back", () => {
  const { result } = setup();
  act(() =>
    result.current.openRecord("tickets", {
      key: ALL_TICKETS,
      record: "T-1",
      from: "All tickets",
    }),
  );
  expect(result.current.wayBack).toBeNull();
});

test("a replaced Workspace shows the tickets in place of a workflow page", () => {
  const { result } = setup();
  act(() => result.current.openRecord("workflow", { key: "project-1" }));
  act(() => result.current.reset());
  expect(result.current.place).toMatchObject({
    view: "tickets",
    key: ALL_TICKETS,
  });
});
