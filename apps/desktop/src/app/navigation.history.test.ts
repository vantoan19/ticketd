// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, expect, test } from "vitest";
import { ALL_TICKETS } from "@/features/tickets/tickets-place";
import { useBackLayer } from "@/lib/back-layers";
import { useNavigation, WORKSPACE_GRAPH } from "./navigation";

// Without globals nothing unmounts by itself, and a Back layer left registered
// would take the next test's Back.
afterEach(cleanup);

const setup = () => renderHook(() => useNavigation());
type Hook = ReturnType<typeof setup>["result"];
const view = (result: Hook) => result.current.place.view;

const READY = "ready:all:";
const TRASH = "trash:all:";

test("a direct Ticket link wins over a late Today launch without a duplicate step", () => {
  const { result } = setup();
  act(() =>
    result.current.openRecord("tickets", { key: ALL_TICKETS, record: "T-1" }),
  );
  act(() => result.current.startToday());
  expect(result.current.place).toMatchObject({
    view: "tickets",
    record: "T-1",
  });
  act(() => result.current.back());
  expect(result.current.place).toMatchObject({ view: "tickets", record: null });
  act(() => result.current.forward());
  expect(result.current.place.record).toBe("T-1");
});

test("a sidebar move adds a step that Back and Forward retrace", () => {
  const { result } = setup();
  act(() => result.current.goTo("chats"));
  act(() => result.current.goTo("inbox"));
  act(() => result.current.back());
  expect(view(result)).toBe("chats");
  act(() => result.current.back());
  expect(view(result)).toBe("tickets");
  act(() => result.current.forward());
  act(() => result.current.forward());
  expect(view(result)).toBe("inbox");
});

test("going to the destination already shown adds no step", () => {
  const { result } = setup();
  act(() => result.current.goTo("chats"));
  act(() => result.current.goTo("chats"));
  act(() => result.current.back());
  expect(view(result)).toBe("tickets");
});

test("a scope of the same view is a step of its own, and Back names its key", () => {
  const { result } = setup();
  act(() => result.current.goTo("tickets", { key: READY }));
  act(() => result.current.goTo("tickets", { key: TRASH }));
  expect(result.current.place.key).toBe(TRASH);
  act(() => result.current.back());
  expect(result.current.place.key).toBe(READY);
  act(() => result.current.back());
  expect(result.current.place.key).toBe(ALL_TICKETS);
});

test("discarding unavailable scopes skips duplicate visits and keeps distinct records", () => {
  const { result } = setup();
  const projectA = "all:project-a:";
  const projectB = "all:project-b:";
  const nav = result.current;
  act(() => {
    nav.goTo("inbox");
    nav.goTo("tickets", { key: projectA });
    nav.goTo("inbox");
    nav.goTo("today");
    nav.goTo("tickets", { key: projectB });
    nav.openRecord("documents", { record: "doc-a" });
    nav.goTo("tickets", { key: projectA });
    nav.openRecord("documents", { record: "doc-a" });
    nav.openRecord("documents", { record: "doc-b" });
    for (let step = 0; step < 4; step++) nav.back();
    nav.replaceUnavailable(
      "tickets",
      ALL_TICKETS,
      (key) => key === projectA || key === projectB,
    );
  });
  expect(result.current.place).toMatchObject({
    view: "tickets",
    key: ALL_TICKETS,
  });
  for (const prior of ["today", "inbox", "tickets"]) {
    act(nav.back);
    expect(view(result)).toBe(prior);
  }
  for (const next of ["inbox", "today", "tickets", "documents"]) {
    act(nav.forward);
    expect(view(result)).toBe(next);
  }
  expect(result.current.place.record).toBe("doc-a");
  act(nav.forward);
  expect(result.current.place.record).toBe("doc-b");
});

test("a move that names no key keeps the scope on screen", () => {
  const { result } = setup();
  act(() => result.current.goTo("tickets", { key: READY }));
  act(() => result.current.goTo("tickets"));
  expect(result.current.place.key).toBe(READY);
  act(() => result.current.back());
  expect(result.current.place.key).toBe(ALL_TICKETS);
});

test("opening a record from a link adds a step; walking a list replaces one", () => {
  const { result } = setup();
  act(() => result.current.walk("T-1"));
  act(() => result.current.walk("T-2"));
  act(() => result.current.openRecord("tickets", { record: "T-9" }));
  expect(result.current.place.record).toBe("T-9");
  act(() => result.current.back());
  // Back never replays T-1: the walk left only the row it ended on.
  expect(result.current.place.record).toBe("T-2");
  act(() => result.current.back());
  expect(result.current.place.record).toBe("T-2");
});

test("opening the record already open adds no step", () => {
  const { result } = setup();
  act(() => result.current.openRecord("tickets", { record: "T-1" }));
  act(() => result.current.openRecord("tickets", { record: "T-1" }));
  act(() => result.current.back());
  expect(result.current.place.record).toBeNull();
});

test("a new step after Back drops Forward", () => {
  const { result } = setup();
  act(() => result.current.goTo("chats"));
  act(() => result.current.goTo("inbox"));
  act(() => result.current.back());
  act(() => result.current.goTo("documents"));
  act(() => result.current.forward());
  expect(view(result)).toBe("documents");
  act(() => result.current.back());
  expect(view(result)).toBe("chats");
});

test("closing a record opened beside its origin leaves no empty step behind", () => {
  const { result } = setup();
  act(() => result.current.goTo("chats"));
  act(() =>
    result.current.openRecord("chats", { key: "chat-1", record: "T-1" }),
  );
  expect(result.current.place.record).toBe("T-1");
  act(() => result.current.walk(null));
  expect(result.current.place.record).toBeNull();
  act(() => result.current.back());
  expect(view(result)).toBe("tickets");
});

test("Back from a record beside its origin closes it first, and Forward reopens it", () => {
  const { result } = setup();
  act(() => result.current.goTo("chats"));
  act(() => result.current.openRecord("chats", { record: "T-1" }));
  act(() => result.current.back());
  expect(view(result)).toBe("chats");
  expect(result.current.place.record).toBeNull();
  act(() => result.current.forward());
  expect(result.current.place.record).toBe("T-1");
});

test("leaving a view and coming back resumes its open record", () => {
  const { result } = setup();
  act(() => result.current.goTo("chats"));
  act(() => result.current.openRecord("chats", { record: "T-1" }));
  act(() => result.current.goTo("inbox"));
  act(() => result.current.goTo("chats"));
  expect(result.current.place.record).toBe("T-1");
});

test("Back reports the step it arrived on so the views can restore it", () => {
  const arrived: unknown[] = [];
  const { result } = renderHook(() =>
    useNavigation({ onArrive: (place) => arrived.push(place) }),
  );
  act(() => result.current.goTo("tickets", { key: READY }));
  act(() => result.current.back());
  act(() => result.current.forward());
  expect(arrived).toMatchObject([
    { view: "tickets", key: ALL_TICKETS },
    { view: "tickets", key: READY },
  ]);
});

test("Back restores a graph that was open, and Forward leaves it", () => {
  const { result } = setup();
  act(() => result.current.openGraph("T-KQ1"));
  act(() => result.current.goTo("chats"));
  expect(result.current.place.graphOrigin).toBeNull();
  act(() => result.current.back());
  expect(result.current.place.graphOrigin).toBe("T-KQ1");
  expect(result.current.graph.local).toBe("T-KQ1");
  act(() => result.current.forward());
  expect(view(result)).toBe("chats");
});

test("Settings keeps its way back through Back and Forward", () => {
  const { result } = setup();
  act(() => result.current.goTo("attachments"));
  act(() => result.current.goTo("settings"));
  act(() => result.current.back());
  act(() => result.current.forward());
  expect(result.current.wayBack?.to).toBe("attachments");
});

test("Back closes an open layer before it leaves the place", () => {
  let closed = 0;
  const { result } = renderHook(() => {
    useBackLayer(true, () => closed++);
    return useNavigation();
  });
  act(() => result.current.goTo("chats"));
  act(() => result.current.back());
  expect(closed).toBe(1);
  expect(view(result)).toBe("chats");
});

test("Back and Forward keep the scope a destination was last used with", () => {
  const { result } = setup();
  act(() => result.current.goTo("inbox"));
  act(() => result.current.goTo("tickets", { key: READY }));
  act(() => result.current.goTo("chats"));
  act(() => result.current.back());
  act(() => result.current.back());
  expect(view(result)).toBe("inbox");
  act(() => result.current.goTo("tickets"));
  expect(result.current.place.key).toBe(READY);
});

test("Back onto an earlier ticket scope does not overwrite the last-used scope", () => {
  const { result } = setup();
  act(() => result.current.goTo("tickets", { key: READY }));
  act(() => result.current.goTo("chats"));
  act(() => result.current.back());
  act(() => result.current.back());
  expect(result.current.place.key).toBe(ALL_TICKETS);
  act(() => result.current.goTo("tickets"));
  expect(result.current.place.key).toBe(READY);
});

test("Back and Forward restore each graph step's plan scope and dependencies mode", () => {
  const { result } = setup();
  act(() =>
    result.current.openGraph(WORKSPACE_GRAPH, { workspacePlan: "plan-a" }),
  );
  act(() => result.current.goTo("tickets", { key: READY }));
  act(() =>
    result.current.openGraph(WORKSPACE_GRAPH, { workspacePlan: "plan-b" }),
  );
  expect(result.current.graph.workspacePlan).toBe("plan-b");
  act(() => result.current.back());
  expect(result.current.place.graphOrigin).toBe(WORKSPACE_GRAPH);
  expect(result.current.graph.workspacePlan).toBe("plan-a");
  act(() => result.current.forward());
  expect(result.current.graph.workspacePlan).toBe("plan-b");

  act(() => result.current.goTo("chats"));
  act(() => result.current.openGraph("T-1", { dependencies: true }));
  act(() => result.current.goTo("inbox"));
  act(() => result.current.openGraph("T-2", { dependencies: false }));
  expect(result.current.graph.localDependencies).toBe(false);
  act(() => result.current.back());
  expect(result.current.place.graphOrigin).toBe("T-1");
  expect(result.current.graph.localDependencies).toBe(true);

  // `graph: "leave"` preserves the graph options on the new step too.
  act(() =>
    result.current.openGraph(WORKSPACE_GRAPH, { workspacePlan: "plan-a" }),
  );
  act(() => result.current.goTo("documents", { graph: "leave" }));
  act(() => result.current.goTo("attachments"));
  act(() =>
    result.current.openGraph(WORKSPACE_GRAPH, { workspacePlan: "plan-b" }),
  );
  act(() => result.current.back());
  expect(view(result)).toBe("documents");
  expect(result.current.place.graphOrigin).toBe(WORKSPACE_GRAPH);
  expect(result.current.graph.workspacePlan).toBe("plan-a");
});

test("Settings return label falls back to Documents when the Documents Place holds a different record", () => {
  const { result } = setup();
  act(() => {
    result.current.places.remember("documents", "documents", {
      open: "doc-a",
      title: "Doc A",
      scroll: 0,
    });
    result.current.goTo("documents");
    result.current.walk("doc-a");
    result.current.goTo("settings");
  });
  expect(result.current.wayBack?.name).toBe("Doc A");

  act(() => {
    result.current.goTo("automations");
    result.current.places.remember("documents", "documents", {
      open: "doc-b",
      title: "Doc B",
      scroll: 0,
    });
    result.current.openRecord("documents", { record: "doc-b" });
  });
  act(() => result.current.back());
  act(() => result.current.back());
  expect(view(result)).toBe("settings");
  expect(result.current.wayBack?.to).toBe("documents");
  expect(result.current.wayBack?.name).toBe("Documents");
});

test("Back to a local graph restores the Plan of its underlying Workspace graph", () => {
  const { result } = setup();
  act(() =>
    result.current.openGraph(WORKSPACE_GRAPH, { workspacePlan: "plan-a" }),
  );
  act(() => result.current.showGraph("T-1", { dependencies: false }));
  act(() => result.current.goTo("tickets", { key: READY }));
  act(() =>
    result.current.openGraph(WORKSPACE_GRAPH, { workspacePlan: "plan-b" }),
  );
  expect(result.current.graph.workspacePlan).toBe("plan-b");

  act(() => result.current.back());
  expect(result.current.place.graphOrigin).toBe("T-1");
  expect(result.current.graph.workspacePlan).toBe("plan-a");

  act(() => {
    result.current.closeGraph("local");
    result.current.showGraph(WORKSPACE_GRAPH);
  });
  expect(result.current.place.graphOrigin).toBe(WORKSPACE_GRAPH);
  expect(result.current.graph.workspacePlan).toBe("plan-a");
});

test("Forward onto a destination that closed the graph does not inherit a graph return path", () => {
  const { result } = setup();
  act(() => result.current.openGraph(WORKSPACE_GRAPH));
  act(() => result.current.goTo("attachments"));
  expect(result.current.graph.workspaceOpen).toBe(false);

  act(() => result.current.back());
  expect(result.current.place.graphOrigin).toBe(WORKSPACE_GRAPH);
  expect(result.current.graph.workspaceOpen).toBe(true);

  act(() => result.current.forward());
  expect(view(result)).toBe("attachments");
  expect(result.current.place.graphOrigin).toBeNull();
  expect(result.current.graph.workspaceOpen).toBe(false);
  expect(result.current.graph.local).toBeNull();

  // Conversely, a record opened from the graph via keepGraph preserves its return path.
  act(() => result.current.back());
  act(() =>
    result.current.keepGraph(() => {
      result.current.showGraph(null);
      result.current.openRecord("tickets", { record: "T-1" });
    }),
  );
  expect(result.current.graph.workspaceOpen).toBe(true);
  act(() => result.current.goTo("attachments"));
  expect(result.current.graph.workspaceOpen).toBe(false);
  act(() => result.current.back());
  expect(result.current.place.record).toBe("T-1");
  expect(result.current.graph.workspaceOpen).toBe(true);
});

test("PlaceStore.clear drops every destination's remembered place", () => {
  const { result } = setup();
  act(() => {
    result.current.places.remember("documents", "documents", {
      open: "doc-a",
      title: "Doc A",
      scroll: 10,
    });
    result.current.places.remember("inbox", "inbox", { selected: "entry:1" });
    result.current.places.clear?.();
  });
  expect(
    result.current.places.recall("documents", "documents"),
  ).toBeUndefined();
  expect(result.current.places.recall("inbox", "inbox")).toBeUndefined();
});

test("reset clears history, graphs and places from a replaced Workspace", () => {
  const { result } = setup();
  act(() => {
    result.current.places.remember("documents", "documents", {
      open: "old-doc",
      title: "Old",
      scroll: 0,
    });
    result.current.openRecord("tickets", { key: READY, record: "T-OLD" });
    result.current.openGraph("T-OLD");
    result.current.goTo("settings");
  });
  act(() => result.current.reset());
  expect(view(result)).toBe("settings");
  expect(
    result.current.places.recall("documents", "documents"),
  ).toBeUndefined();
  expect(result.current.graph.local).toBeNull();
  expect(result.current.graph.workspaceOpen).toBe(false);
  expect(result.current.wayBack).toMatchObject({
    to: "tickets",
    name: "All tickets",
    key: ALL_TICKETS,
  });

  act(() => result.current.back());
  expect(result.current.place).toEqual({
    view: "tickets",
    graphOrigin: null,
    key: ALL_TICKETS,
    record: null,
  });
  // No earlier steps from the old Workspace remain.
  act(() => result.current.back());
  expect(result.current.place.record).toBeNull();
  expect(result.current.place.key).toBe(ALL_TICKETS);

  // Entering Settings from Chats keeps Back to Chats without any old Chat record or key.
  act(() => {
    result.current.openRecord("chats", { key: "old-chat", record: "T-OLD" });
    result.current.goTo("settings");
    result.current.reset();
  });
  expect(result.current.wayBack).toMatchObject({ to: "chats", name: "Chats" });
  act(() => result.current.back());
  expect(result.current.place).toEqual({
    view: "chats",
    graphOrigin: null,
    key: null,
    record: null,
  });
});
