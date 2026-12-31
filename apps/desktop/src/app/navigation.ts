import { useEffect, useMemo, useRef, useState } from "react";
import type { View } from "@/components/layout/WorkspaceSidebar";
import {
  DOCUMENTS_PLACE_KEY,
  type DocumentsPlace,
} from "@/features/documents/documents-place";
import {
  FILES_PLACE_KEY,
  type FilesPlace,
} from "@/features/attachments/files-place";
import type { ArtifactsPlace } from "@/features/artifacts/artifacts-place";
import {
  ALL_TICKETS,
  type InboxPlace,
  type TicketsPlace,
} from "@/features/tickets/tickets-place";
import { closeBackLayer } from "@/lib/back-layers";

/**
 * The shell's navigation module: the one owner of where you are.
 *
 * It holds the window's history (see `Step`), the graph shown over the current
 * step, and the way back that Settings and Documents each name. The shell and
 * the views read and change them only through `useNavigation`. State lives in
 * memory for the window; it is never saved or synced (ADR 0011).
 *
 * Each destination also keeps its Place: what it shows when you leave it (see
 * `PlaceStore`). A step says which place to come back to (its destination, the
 * place key and the open record); the place store holds the rest, as far as it
 * does.
 */

/** The graph id that stands for the whole Workspace's graph. */
export const WORKSPACE_GRAPH = "__workspace__";

/** Each destination by name, for "Back to …". */
const DESTINATION_NAMES = {
  tickets: "All tickets",
  projects: "Projects",
  "archived-projects": "Projects",
  plans: "Plans",
  "archived-plans": "Archived Plans",
  settings: "Settings",
  inbox: "Inbox",
  today: "Today",
  documents: "Documents",
  artifacts: "Artifacts",
  attachments: "Files",
  whiteboards: "Whiteboards",
  chats: "Chats",
  agents: "Agents",
  automations: "Automations",
  workflow: "Workflow",
} as const satisfies Record<View, string>;

/** A destination's name in the sidebar. */
export const destinationName = (view: View): string => DESTINATION_NAMES[view];

/** What a record's origin says about the way back to it. */
export interface Origin {
  /** The whole accessible label, or null to use the destination's name. */
  label: string | null;
  /** Show the return crumb in place of the reader's own Back button. */
  preferReturnCrumb: boolean;
}

/** The named control that returns to the place a jump or link replaced. */
export interface WayBack extends Origin {
  to: View;
  /**
   * What the way back names: the record left open there (a file name or a
   * Document title), else the destination's sidebar name.
   */
  name: string;
  /** Scope key of the step Back returns to, when present. */
  key?: string;
  /** Record open on the step Back returns to, when present. */
  record?: string;
}

/**
 * What each destination remembers, by name. A destination that keeps a place
 * adds its entry here and gets `recall`, `remember` and `forget` typed for it.
 */
export interface Places {
  tickets: TicketsPlace;
  artifacts: ArtifactsPlace;
  /** Files: the destination is named `attachments`. */
  attachments: FilesPlace;
  documents: DocumentsPlace;
  inbox: InboxPlace;
}

/**
 * A remembered place per destination, held in memory for the window's session
 * and nowhere else: never saved to preferences, never synced (ADR 0011).
 *
 * A destination may keep several places under keys of its own, such as the
 * ticket scopes. A view reads its place with `recall` when it is shown and calls
 * `remember` as the person works, so the place outlives the view unmounting.
 * Remembering is a plain write with no render. A recalled record that no longer
 * resolves is the view's to drop: it `forget`s the place or remembers it
 * without the record, and shows nothing broken.
 */
export interface PlaceStore {
  recall: <D extends keyof Places>(
    destination: D,
    key: string,
  ) => Places[D] | undefined;
  remember: <D extends keyof Places>(
    destination: D,
    key: string,
    place: Places[D],
  ) => void;
  forget: (destination: keyof Places, key: string) => void;
  clear?: () => void;
}

function placeStore(): PlaceStore {
  const places = new Map<string, unknown>();
  const at = (destination: string, key: string) => `${destination}\0${key}`;
  return {
    recall: <D extends keyof Places>(destination: D, key: string) =>
      places.get(at(destination, key)) as Places[D] | undefined,
    remember: (destination, key, place) =>
      void places.set(at(destination, key), place),
    forget: (destination, key) => void places.delete(at(destination, key)),
    clear: () => void places.clear(),
  };
}

/** Where you are: a step of the history, without how you got there. */
export interface Place {
  view: View;
  /** The graph on screen over the view, or null. */
  graphOrigin: string | null;
  /** The destination's own place key, such as a ticket scope; null for none. */
  key: string | null;
  /** The record open in the destination, or beside its origin; null for none. */
  record: string | null;
}

/** Options that travel with a graph on a history step. */
export interface GraphOptions {
  /** Local graph: show only dependencies rather than all connections. */
  dependencies?: boolean;
  /** Workspace graph: focus on one Plan, or null for the whole Workspace. */
  workspacePlan?: string | null;
}

/** Graph context belonging to a history step so Back and Forward restore it. */
interface StepGraph {
  local: string | null;
  localDependencies: boolean;
  workspaceOpen: boolean;
  workspacePlan: string | null;
}

/** One step of the window's history. */
interface Step extends Place {
  /** How a record in Documents was reached, for its way back. */
  origin?: Origin;
  /** The place a jump or link replaced, by name: "Trash". */
  from?: string;
  /** Graph state belonging to this step (both shown and hidden return paths). */
  graph?: StepGraph;
}

/** Graphs stay mounted (hidden) once opened, so coming back restores them. */
export interface GraphState {
  local: string | null;
  localDependencies: boolean;
  workspaceOpen: boolean;
  workspaceMounted: boolean;
  workspacePlan: string | null;
}

interface State {
  /** The window's history, oldest first. Steps after `index` are Forward. */
  steps: Step[];
  index: number;
  /**
   * The scope and record each destination was last used with. It lives outside
   * the history, so Back and Forward never lose what a destination was left on.
   */
  used: Partial<Record<View, Pick<Place, "key" | "record">>>;
  /**
   * The graph on screen over the step. A step keeps the graph it opened with, so
   * hiding the graph for a jump still lets Back return to it.
   */
  shown: string | null;
  graph: GraphState;
}

/** `close` shuts every graph, `hide` keeps them open but off screen. */
type GraphMode = "close" | "hide" | "leave";

type Action =
  | { type: "go"; view: View; key?: string; graph: GraphMode }
  | {
      type: "open";
      view: View;
      origin?: Origin;
      from?: string;
      key?: string;
      record?: string | null;
      promote?: boolean;
      graph: GraphMode;
    }
  | { type: "graph"; id: string; options?: GraphOptions }
  | { type: "show"; id: string | null; options?: GraphOptions }
  | { type: "close"; which: "workspace" | "local" }
  | { type: "clear" }
  | { type: "reset" }
  | { type: "walk"; record: string | null }
  | {
      type: "discard";
      key: string;
      unavailable: (key: string | null) => boolean;
    }
  | { type: "back" }
  | { type: "forward" };

const closedGraphs: StepGraph = {
  local: null,
  localDependencies: false,
  workspaceOpen: false,
  workspacePlan: null,
};

const initial: State = {
  steps: [
    { view: "tickets", graphOrigin: null, key: ALL_TICKETS, record: null },
  ],
  index: 0,
  used: { tickets: { key: ALL_TICKETS, record: null } },
  shown: null,
  graph: {
    ...closedGraphs,
    workspaceMounted: false,
  },
};

const replaceAt = (steps: Step[], at: number, step: Step) =>
  steps.map((old, index) => (index === at ? step : old));

function lastOf(steps: Step[], test: (step: Step) => boolean) {
  for (let at = steps.length - 1; at >= 0; at--)
    if (test(steps[at] as Step)) return steps[at];
  return undefined;
}

const currentOf = (state: State): Step => state.steps[state.index] as Step;

/** The step on screen is now what its destination was last used with. */
function using(state: State): State {
  const { view, key, record } = currentOf(state);
  return { ...state, used: { ...state.used, [view]: { key, record } } };
}

const samePlace = (a: Place, b: Place) =>
  a.view === b.view &&
  a.key === b.key &&
  a.record === b.record &&
  a.graphOrigin === b.graphOrigin;

const stepGraphOf = (graph: GraphState): StepGraph => ({
  local: graph.local,
  localDependencies: graph.localDependencies,
  workspaceOpen: graph.workspaceOpen,
  workspacePlan: graph.workspacePlan,
});

function restoredGraphs(step: Step): StepGraph {
  const saved = step.graph ?? closedGraphs;
  if (step.graphOrigin === WORKSPACE_GRAPH)
    return { ...saved, workspaceOpen: true };
  if (step.graphOrigin) return { ...saved, local: step.graphOrigin };
  return saved;
}

/** Pruning can merge visits only when Back or Forward would restore the same state. */
function sameHistoryStep(a: Step, b: Step): boolean {
  if (
    !samePlace(a, b) ||
    a.from !== b.from ||
    a.origin?.label !== b.origin?.label ||
    a.origin?.preferReturnCrumb !== b.origin?.preferReturnCrumb
  )
    return false;
  const left = restoredGraphs(a);
  const right = restoredGraphs(b);
  return (
    left.local === right.local &&
    left.localDependencies === right.localDependencies &&
    left.workspaceOpen === right.workspaceOpen &&
    left.workspacePlan === right.workspacePlan
  );
}

/** Show `id` over its view, opening the graph it names if it was not open. */
function withGraph(
  graph: GraphState,
  id: string,
  options?: GraphOptions,
): GraphState {
  const workspace = id === WORKSPACE_GRAPH;
  return {
    local: workspace ? graph.local : id,
    localDependencies:
      !workspace && options?.dependencies !== undefined
        ? options.dependencies
        : graph.localDependencies,
    workspaceOpen: workspace || graph.workspaceOpen,
    workspaceMounted: graph.workspaceMounted || workspace,
    workspacePlan:
      options?.workspacePlan !== undefined
        ? options.workspacePlan
        : graph.workspacePlan,
  };
}

/** Add a step after the current one, dropping Forward, unless it changes nothing. */
function push(state: State, step: Step): State {
  if (samePlace(currentOf(state), step)) return state;
  const steps = [...state.steps.slice(0, state.index + 1), step];
  return using({ ...state, steps, index: steps.length - 1 });
}

function graphAfter(state: State, mode: GraphMode): State["graph"] {
  return mode === "close"
    ? { ...state.graph, local: null, workspaceOpen: false }
    : state.graph;
}

/**
 * A move to `view`. The key defaults to the scope on screen when the view does
 * not change, and otherwise to the one the view was last used with, wherever Back
 * and Forward have since moved. The record is the one the view had under that key, so a view comes back as it was left.
 */
function arrive(
  state: State,
  view: View,
  mode: GraphMode,
  options: {
    key?: string;
    record?: string | null;
    origin?: Origin;
    from?: string;
    promote?: boolean;
  } = {},
): State {
  const here = currentOf(state);
  const last = state.used[view];
  const key = options.key ?? last?.key ?? null;
  const record =
    options.record !== undefined
      ? options.record
      : last && last.key === key
        ? last.record
        : null;
  const graphOrigin = mode === "leave" ? state.shown : null;
  const nextGraph = graphAfter(state, mode);
  const step: Step = {
    view,
    graphOrigin,
    key,
    record,
    graph: stepGraphOf(nextGraph),
  };
  // Documents is the one destination that remembers where a record came from.
  if (view === "documents" && options.origin && here.view !== "documents")
    step.origin = options.origin;
  // Only a move to another place (or promoting a record to main) replaced something worth naming.
  if (
    options.from &&
    (options.promote || view !== here.view || key !== here.key)
  )
    step.from = options.from;
  return push({ ...state, shown: graphOrigin, graph: nextGraph }, step);
}

/**
 * The record a destination has open, by name, for Settings' way back. Tickets
 * are named by the shell, which knows the scope that holds the open ticket.
 */
function openRecordName(
  to: View,
  record: string | null,
  places?: PlaceStore,
): string | undefined {
  if (to === "attachments")
    return places?.recall("attachments", FILES_PLACE_KEY)?.open?.display_name;
  if (to === "documents") {
    const place = places?.recall("documents", DOCUMENTS_PLACE_KEY);
    return record && place?.open === record
      ? place.title || undefined
      : undefined;
  }
  return undefined;
}

function wayBackOf(state: State, places?: PlaceStore): WayBack | null {
  const here = currentOf(state);
  if (here.view === "settings") {
    const before = lastOf(
      state.steps.slice(0, state.index),
      (step) => step.view !== "settings",
    );
    const to = before?.view ?? "tickets";
    return {
      to,
      name:
        openRecordName(to, before?.record ?? null, places) ??
        DESTINATION_NAMES[to],
      label: null,
      preferReturnCrumb: false,
      ...(before?.key != null && { key: before.key }),
      ...(before?.record != null && { record: before.record }),
    };
  }
  const previous = state.steps[state.index - 1];
  if (here.from && previous)
    return {
      to: previous.view,
      name: here.from,
      label: null,
      preferReturnCrumb: false,
    };
  if (here.view === "documents" && here.origin && previous)
    return {
      ...here.origin,
      to: previous.view,
      name: DESTINATION_NAMES[previous.view],
    };
  return null;
}

/** Move to another step, showing the graph that step had open. */
function moveTo(state: State, index: number): State {
  const step = state.steps[index];
  if (!step) return state;
  const saved = restoredGraphs(step);
  const graph = {
    ...saved,
    workspaceMounted: state.graph.workspaceMounted || saved.workspaceOpen,
  };
  // Back and Forward move the history cursor without overwriting what each
  // destination was last used with.
  return { ...state, index, shown: step.graphOrigin, graph };
}

function reduce(state: State, action: Action): State {
  switch (action.type) {
    case "go":
      return arrive(state, action.view, action.graph, {
        ...(action.key !== undefined && { key: action.key }),
      });
    case "open":
      return arrive(state, action.view, action.graph, {
        ...(action.key !== undefined && { key: action.key }),
        ...(action.record !== undefined && { record: action.record }),
        ...(action.origin && { origin: action.origin }),
        ...(action.from && { from: action.from }),
        ...(action.promote && { promote: action.promote }),
      });
    case "graph": {
      const graph = withGraph(state.graph, action.id, action.options);
      const here: Step = {
        ...currentOf(state),
        graphOrigin: action.id,
        graph: stepGraphOf(graph),
      };
      return {
        ...state,
        shown: action.id,
        steps: replaceAt(state.steps, state.index, here),
        graph,
      };
    }
    case "show": {
      const local = action.id && action.id !== WORKSPACE_GRAPH;
      const graph: GraphState = {
        ...state.graph,
        ...(local && { local: action.id }),
        ...(local &&
          action.options?.dependencies !== undefined && {
            localDependencies: action.options.dependencies,
          }),
        ...(action.id === WORKSPACE_GRAPH &&
          action.options?.workspacePlan !== undefined && {
            workspacePlan: action.options.workspacePlan,
          }),
      };
      // Hiding the graph for a jump leaves the step that shows it as it was, so
      // Back returns to the graph.
      const steps = action.id
        ? replaceAt(state.steps, state.index, {
            ...currentOf(state),
            graphOrigin: action.id,
            graph: stepGraphOf(graph),
          })
        : state.steps;
      return {
        ...state,
        steps,
        shown: action.id,
        graph,
      };
    }
    case "close": {
      const here = currentOf(state);
      const graph: GraphState =
        action.which === "workspace"
          ? { ...state.graph, workspaceOpen: false }
          : { ...state.graph, local: null };
      const clearOrigin =
        here.graphOrigin !== null &&
        (action.which === "workspace"
          ? here.graphOrigin === WORKSPACE_GRAPH
          : here.graphOrigin !== WORKSPACE_GRAPH);
      const steps = replaceAt(state.steps, state.index, {
        ...here,
        ...(clearOrigin && { graphOrigin: null }),
        graph: stepGraphOf(graph),
      });
      return {
        ...state,
        steps,
        shown: null,
        graph,
      };
    }
    case "clear": {
      const here = { ...currentOf(state) };
      delete here.origin;
      return { ...state, steps: replaceAt(state.steps, state.index, here) };
    }
    case "reset": {
      const here = currentOf(state);
      const before =
        here.view === "settings"
          ? lastOf(
              state.steps.slice(0, state.index),
              (step) => step.view !== "settings",
            )
          : undefined;
      // A replaced Workspace drops place keys, and a workflow page is nothing
      // without its Project.
      const keyed = (view: View) => (view === "workflow" ? "tickets" : view);
      const originView = keyed(before?.view ?? "tickets");
      const view = keyed(here.view);
      const base: Step = {
        view: originView,
        graphOrigin: null,
        key: originView === "tickets" ? ALL_TICKETS : null,
        record: null,
      };
      const steps: Step[] =
        here.view === "settings"
          ? [
              base,
              { view: "settings", graphOrigin: null, key: null, record: null },
            ]
          : [
              {
                view,
                graphOrigin: null,
                key: view === "tickets" ? ALL_TICKETS : null,
                record: null,
              },
            ];
      return {
        steps,
        index: steps.length - 1,
        used: { tickets: { key: ALL_TICKETS, record: null } },
        shown: null,
        graph: {
          ...closedGraphs,
          workspaceMounted: state.graph.workspaceMounted,
        },
      };
    }
    case "walk": {
      const here = currentOf(state);
      if (here.record === action.record) return state;
      const walked: Step = {
        ...here,
        record: action.record,
        // Closing a ticket beside a Chat returns to an ordinary Chats or Inbox
        // step (no Chat key) so it collapses onto the step before it.
        ...((here.view === "chats" || here.view === "inbox") &&
          action.record === null && { key: null }),
      };
      const previous = state.steps[state.index - 1];
      // Closing what a step opened leaves the step before it, not a twin of it.
      if (previous && samePlace(previous, walked))
        return using({
          ...state,
          steps: state.steps.filter((_, at) => at !== state.index),
          index: state.index - 1,
        });
      return using({
        ...state,
        steps: replaceAt(state.steps, state.index, walked),
      });
    }
    case "discard": {
      const { view } = currentOf(state);
      const keepSteps = (steps: Step[]) => {
        const kept: Step[] = [];
        for (const step of steps) {
          if (step.view === view && action.unavailable(step.key)) continue;
          const previous = kept.at(-1);
          if (!previous || !sameHistoryStep(previous, step)) kept.push(step);
        }
        return kept;
      };
      const before = keepSteps(state.steps.slice(0, state.index));
      const after = keepSteps(state.steps.slice(state.index + 1));
      const fallback: Step = {
        view,
        key: action.key,
        record: null,
        graphOrigin: null,
      };
      const previous = before.at(-1);
      if (previous && sameHistoryStep(previous, fallback)) before.pop();
      if (after[0] && sameHistoryStep(after[0], fallback)) after.shift();
      return using(
        moveTo(
          { ...state, steps: [...before, fallback, ...after] },
          before.length,
        ),
      );
    }
    case "back":
      return state.index > 0 ? moveTo(state, state.index - 1) : state;
    case "forward":
      return moveTo(state, state.index + 1);
  }
}

export interface GoToOptions {
  /** Change the destination without touching the graph state. */
  graph?: "leave";
  /** The destination's own place key, such as a ticket scope. */
  key?: string;
}

export interface OpenRecordOptions {
  /** How to return from a record in Documents. */
  origin?: Origin;
  key?: string;
  /** The record that opens, or beside its origin. Null opens the scope itself (e.g. a Plan). */
  record?: string | null;
  /**
   * The place a jump or link replaced, by name ("Trash"), for the way back it
   * leaves at the top left. Ignored when the record opens in the place you are in
   * unless `promote` is true.
   */
  from?: string;
  /** Promoted via `Open ↗` or `⌘-click` from a main object: always keep `from` for Back. */
  promote?: boolean;
}

export interface NavigationOptions {
  /** Back or Forward arrived on a step: the views restore their place for it. */
  onArrive?: (place: Place) => void;
}

export interface Navigation {
  /** What is on screen: the destination, any graph over it, and its record. */
  place: Place;
  /** What each destination shows when you come back to it. */
  places: PlaceStore;
  graph: GraphState;
  /** Where Back goes from this place, when a jump or link replaced one. */
  wayBack: WayBack | null;
  /** A lateral move: show a destination (a sidebar move). Adds a step. */
  goTo: (view: View, options?: GoToOptions) => void;
  /**
   * Open a record in a destination, from a link, a chip, the palette, Settings
   * or beside its origin. Adds a step.
   */
  openRecord: (view: View, options?: OpenRecordOptions) => void;
  /**
   * The record on screen changed within its list (J and K, a row clicked): the
   * current step takes it instead of adding one. Null closes the record.
   */
  walk: (record: string | null) => void;
  /** Replaces the unavailable current Place and forgets matching history steps. */
  replaceUnavailable: (
    view: View,
    fallbackKey: string,
    unavailable: (key: string | null) => boolean,
  ) => boolean;
  /** Open a graph: a ticket's or the whole Workspace's. */
  openGraph: (id: string, options?: GraphOptions) => void;
  /** Show a graph already open, or none. */
  showGraph: (id: string | null, options?: GraphOptions) => void;
  closeGraph: (which: "workspace" | "local") => void;
  /** Run `change` so any moves it makes hide the graph rather than close it. */
  keepGraph: (change: () => void) => void;
  /** End the Documents return trip, as following a link out of it does. */
  clearWayBack: () => void;
  /** Drop every remembered place, graph and history step from a replaced Workspace. */
  reset: () => void;
  /** Resolve the launch destination while the person is still at the initial Place. */
  startToday: () => void;
  /** Close the foremost open layer, or else step back in the history. */
  back: () => void;
  forward: () => void;
}

export function useNavigation(options: NavigationOptions = {}): Navigation {
  const [state, setState] = useState(initial);
  // The latest state, so that several changes in one event build on each other
  // and Back can tell what it arrived on.
  const latest = useRef(state);
  const keeping = useRef(false);
  const arrived = useRef(options.onArrive);
  useEffect(() => {
    arrived.current = options.onArrive;
  });
  const [places] = useState(placeStore);
  const methods = useMemo(() => {
    const apply = (action: Action) => {
      const next = reduce(latest.current, action);
      if (next === latest.current) return;
      latest.current = next;
      setState(next);
    };
    const graphMode = () => (keeping.current ? "hide" : "close");
    const step = (action: Action) => {
      const before = latest.current.index;
      apply(action);
      if (latest.current.index !== before) {
        const place = currentOf(latest.current);
        arrived.current?.(place);
      }
    };
    return {
      goTo: (view: View, options?: GoToOptions) =>
        apply({
          type: "go",
          view,
          graph: options?.graph ?? graphMode(),
          ...(options?.key !== undefined && { key: options.key }),
        }),
      openRecord: (view: View, options?: OpenRecordOptions) =>
        apply({ type: "open", view, graph: graphMode(), ...options }),
      walk: (record: string | null) => apply({ type: "walk", record }),
      replaceUnavailable: (
        view: View,
        key: string,
        unavailable: (key: string | null) => boolean,
      ) => {
        const state = latest.current;
        const here = currentOf(state);
        if (here.view !== view || !unavailable(here.key)) return false;
        if (view === "tickets") {
          for (const step of state.steps) {
            if (step.view === view && step.key && unavailable(step.key))
              places.forget(view, step.key);
          }
        }
        apply({ type: "discard", key, unavailable });
        return true;
      },
      openGraph: (id: string, options?: GraphOptions) =>
        apply({ type: "graph", id, ...(options && { options }) }),
      showGraph: (id: string | null, options?: GraphOptions) =>
        apply({ type: "show", id, ...(options && { options }) }),
      closeGraph: (which: "workspace" | "local") =>
        apply({ type: "close", which }),
      keepGraph: (change: () => void) => {
        keeping.current = true;
        try {
          change();
        } finally {
          keeping.current = false;
        }
      },
      clearWayBack: () => apply({ type: "clear" }),
      startToday: () => {
        if (latest.current !== initial) return;
        const next: State = {
          ...initial,
          steps: [
            { view: "today", graphOrigin: null, key: null, record: null },
          ],
        };
        latest.current = next;
        setState(next);
      },
      reset: () => {
        places.clear?.();
        apply({ type: "reset" });
      },
      back: () => {
        if (!closeBackLayer()) step({ type: "back" });
      },
      forward: () => step({ type: "forward" }),
    };
  }, [places]);
  const here = currentOf(state);
  return {
    place: {
      view: here.view,
      graphOrigin: state.shown,
      key: here.key,
      record: here.record,
    },
    places,
    graph: state.graph,
    wayBack: wayBackOf(state, places),
    ...methods,
  };
}
