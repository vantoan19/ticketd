import { useMemo, useReducer, useRef, useState } from "react";
import type { View } from "@/components/layout/WorkspaceSidebar";
import {
  DOCUMENTS_PLACE_KEY,
  type DocumentsPlace,
} from "@/features/documents/documents-place";
import {
  FILES_PLACE_KEY,
  type FilesPlace,
} from "@/features/attachments/files-place";
import type {
  InboxPlace,
  TicketsPlace,
} from "@/features/tickets/tickets-place";

/**
 * The shell's navigation module: the one owner of where you are.
 *
 * It holds the current destination (a sidebar item), the graph shown over it,
 * and the way back that Settings and Documents each remember. The shell and the
 * views read and change them only through `useNavigation`. State lives in
 * memory for the window; it is never saved or synced (ADR 0011).
 *
 * Each destination also keeps its Place: what it shows when you leave it (see
 * `PlaceStore`).
 *
 * Back and Forward retrace history in a later change. Today Back follows the
 * way back the current place names, and Forward does nothing.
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
  documents: "Documents",
  attachments: "Files",
  chats: "Chats",
  automations: "Automations",
} as const satisfies Record<View, string>;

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
}

/**
 * What each destination remembers, by name. A destination that keeps a place
 * adds its entry here and gets `recall`, `remember` and `forget` typed for it.
 */
export interface Places {
  tickets: TicketsPlace;
  /** Files: the sidebar item is named `attachments`. */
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
}

function placeStore(): PlaceStore {
  const places = new Map<string, unknown>();
  const at = (destination: string, key: string) => `${destination}\u0000${key}`;
  return {
    recall: <D extends keyof Places>(destination: D, key: string) =>
      places.get(at(destination, key)) as Places[D] | undefined,
    remember: (destination, key, place) =>
      void places.set(at(destination, key), place),
    forget: (destination, key) => void places.delete(at(destination, key)),
  };
}

export interface Place {
  view: View;
  /** The graph on screen over the view, or null. */
  graphOrigin: string | null;
}

/** Graphs stay mounted (hidden) once opened, so coming back restores them. */
export interface GraphState {
  local: string | null;
  workspaceOpen: boolean;
  workspaceMounted: boolean;
}

interface State {
  view: View;
  graphOrigin: string | null;
  graph: GraphState;
  settingsReturn: View;
  documentReturn: (Origin & { to: View }) | null;
}

/** `close` shuts every graph, `hide` keeps them open but off screen. */
type GraphMode = "close" | "hide" | "leave";

type Action =
  | { type: "go"; view: View; graph: GraphMode }
  | { type: "open"; view: View; origin?: Origin; graph: GraphMode }
  | { type: "graph"; id: string }
  | { type: "show"; id: string | null }
  | { type: "close"; which: "workspace" | "local" }
  | { type: "clear" }
  | { type: "back" };

const initial: State = {
  view: "tickets",
  graphOrigin: null,
  graph: { local: null, workspaceOpen: false, workspaceMounted: false },
  settingsReturn: "tickets",
  documentReturn: null,
};

function go(state: State, view: View, mode: GraphMode): State {
  const next: State = { ...state, view };
  if (mode === "hide") next.graphOrigin = null;
  if (mode === "close") {
    next.graphOrigin = null;
    next.graph = { ...state.graph, local: null, workspaceOpen: false };
  }
  if (view === "settings" && state.view !== "settings")
    next.settingsReturn = state.view;
  return next;
}

/**
 * The record a destination has open, by name, for Settings' way back. Tickets
 * are named by the shell, which knows the scope that holds the open ticket.
 */
function openRecordName(to: View, places?: PlaceStore): string | undefined {
  if (to === "attachments")
    return places?.recall("attachments", FILES_PLACE_KEY)?.open?.display_name;
  if (to === "documents")
    return places?.recall("documents", DOCUMENTS_PLACE_KEY)?.title || undefined;
  return undefined;
}

function wayBackOf(state: State, places?: PlaceStore): WayBack | null {
  if (state.view === "settings")
    return {
      to: state.settingsReturn,
      name:
        openRecordName(state.settingsReturn, places) ??
        DESTINATION_NAMES[state.settingsReturn],
      label: null,
      preferReturnCrumb: false,
    };
  const record = state.documentReturn;
  if (state.view === "documents" && record)
    return { ...record, name: DESTINATION_NAMES[record.to] };
  return null;
}

function reduce(state: State, action: Action): State {
  switch (action.type) {
    case "go":
      return go(state, action.view, action.graph);
    case "open": {
      const next = go(state, action.view, action.graph);
      // Documents is the one destination that remembers where a record came from.
      if (
        action.view === "documents" &&
        action.origin &&
        state.view !== "documents"
      )
        next.documentReturn = { ...action.origin, to: state.view };
      return next;
    }
    case "graph": {
      const workspace = action.id === WORKSPACE_GRAPH;
      return {
        ...state,
        graphOrigin: action.id,
        graph: {
          local: workspace ? null : action.id,
          workspaceOpen: workspace,
          workspaceMounted: state.graph.workspaceMounted || workspace,
        },
      };
    }
    case "show": {
      const local = action.id && action.id !== WORKSPACE_GRAPH;
      return {
        ...state,
        graphOrigin: action.id,
        graph: local ? { ...state.graph, local: action.id } : state.graph,
      };
    }
    case "close":
      return action.which === "workspace"
        ? {
            ...state,
            graphOrigin: null,
            graph: { ...state.graph, workspaceOpen: false },
          }
        : { ...state, graph: { ...state.graph, local: null } };
    case "clear":
      return { ...state, documentReturn: null };
    case "back": {
      const wayBack = wayBackOf(state);
      if (!wayBack) return state;
      const next = go(state, wayBack.to, "close");
      if (state.view === "documents") next.documentReturn = null;
      return next;
    }
  }
}

export interface GoToOptions {
  /** Change the destination without touching the graph state. */
  graph?: "leave";
}

export interface Navigation {
  /** What is on screen: the destination and any graph over it. */
  place: Place;
  /** What each destination shows when you come back to it. */
  places: PlaceStore;
  graph: GraphState;
  /** Where Back goes from this place, when a jump or link replaced one. */
  wayBack: WayBack | null;
  /** A lateral move: show a destination (a sidebar move). */
  goTo: (view: View, options?: GoToOptions) => void;
  /** Open a record in a destination; `origin` names how to return from it. */
  openRecord: (view: View, origin?: Origin) => void;
  /** Open a graph: a ticket's or the whole Workspace's. */
  openGraph: (id: string) => void;
  /** Show a graph already open, or none. */
  showGraph: (id: string | null) => void;
  closeGraph: (which: "workspace" | "local") => void;
  /** Run `change` so any moves it makes hide the graph rather than close it. */
  keepGraph: (change: () => void) => void;
  /** End the Documents return trip, as following a link out of it does. */
  clearWayBack: () => void;
  back: () => void;
  forward: () => void;
}

export function useNavigation(): Navigation {
  const [state, dispatch] = useReducer(reduce, initial);
  const keeping = useRef(false);
  const [places] = useState(placeStore);
  const methods = useMemo(
    () => ({
      goTo: (view: View, options?: GoToOptions) =>
        dispatch({
          type: "go",
          view,
          graph: options?.graph ?? (keeping.current ? "hide" : "close"),
        }),
      openRecord: (view: View, origin?: Origin) =>
        dispatch({
          type: "open",
          view,
          graph: keeping.current ? "hide" : "close",
          ...(origin && { origin }),
        }),
      openGraph: (id: string) => dispatch({ type: "graph", id }),
      showGraph: (id: string | null) => dispatch({ type: "show", id }),
      closeGraph: (which: "workspace" | "local") =>
        dispatch({ type: "close", which }),
      keepGraph: (change: () => void) => {
        keeping.current = true;
        try {
          change();
        } finally {
          keeping.current = false;
        }
      },
      clearWayBack: () => dispatch({ type: "clear" }),
      back: () => dispatch({ type: "back" }),
      // ponytail: stub until history lands; Forward has nothing to redo yet.
      forward: () => {},
    }),
    [],
  );
  return {
    place: { view: state.view, graphOrigin: state.graphOrigin },
    places,
    graph: state.graph,
    wayBack: wayBackOf(state, places),
    ...methods,
  };
}
