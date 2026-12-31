import { previewPageUrl } from "@/features/attachments/html-preview-session";
import type { HtmlPreviewSession } from "@/lib/api/attachments";
import type { ArtifactDesign } from "@/lib/api/bindings/ArtifactDesign";
import type { DesignDestination } from "@/lib/api/bindings/DesignDestination";
import type { DesignScreen } from "@/lib/api/bindings/DesignScreen";

/** A screen, or one state of a screen: what the outline and the canvas show. */
export type Destination = {
  id: string;
  kind: "screen" | "state";
  title: string;
  screen: DesignScreen;
  location: DesignDestination;
  page: string;
  position: { x: number; y: number } | null;
};

/**
 * Whether there is a destination's page to draw: there, there but not in the
 * open preview yet, being written, still to be written, or never written.
 */
export type FrameState =
  "ready" | "loading" | "writing" | "planned" | "missing";

export const OTHER_LANE = "";

export function destinationsOf(design: ArtifactDesign) {
  const screens = new Map(design.screens.map((screen) => [screen.id, screen]));
  const found = new Map<string, Destination>();
  for (const screen of design.screens)
    found.set(screen.id, {
      id: screen.id,
      kind: "screen",
      title: screen.title,
      screen,
      location: screen.destination,
      page: screen.page,
      position: screen.position,
    });
  for (const state of design.states) {
    const screen = screens.get(state.screen);
    if (screen)
      found.set(state.id, {
        id: state.id,
        kind: "state",
        title: state.title,
        screen,
        location: state.destination,
        page: state.page,
        position: state.position,
      });
  }
  return found;
}

/** The flow to show for a destination: the current one while it holds it. */
export function flowFor(
  design: ArtifactDesign,
  destination: string,
  current: string | null,
) {
  const holds = design.flows.filter((flow) => flow.steps.includes(destination));
  return (holds.find((flow) => flow.id === current) ?? holds[0])?.id ?? null;
}

/** One section per flow, then whatever no flow names. */
export function lanesOf(design: ArtifactDesign) {
  const listed = new Set(design.flows.flatMap((flow) => flow.steps));
  const other = [...design.screens, ...design.states]
    .map(({ id }) => id)
    .filter((id) => !listed.has(id));
  return [
    ...design.flows,
    ...(other.length ? [{ id: OTHER_LANE, title: "Other", steps: other }] : []),
  ];
}

export function matchDestination(
  destinations: Map<string, Destination>,
  reached: { path: string; query: string; hash: string },
) {
  for (const { id, location } of destinations.values())
    if (
      location.file === reached.path &&
      location.query === reached.query &&
      location.hash === reached.hash
    )
      return id;
  return null;
}

export function frameSource(
  session: HtmlPreviewSession,
  { file, query, hash }: DesignDestination,
) {
  return (
    previewPageUrl(session, file) +
    (query && `?${query}`) +
    (hash && `#${hash}`)
  );
}

/** Where a played prototype is. */
export type Play = {
  selected: string;
  flow: string | null;
  /** Where Back returns to. */
  history: string[];
  /** Counts the moves the viewer asked for, which the played frame must follow. */
  command: number;
  /** Counts restarts, each of which loads a fresh frame. */
  run: number;
};

export type PlayAction =
  /** From the screen you are at, else from the flow's first step. */
  | { type: "play"; from: string | null; flow: string | null }
  | { type: "stop" }
  | { type: "flow"; id: string }
  | { type: "back" }
  | { type: "restart" }
  | { type: "reached"; id: string };

const stepsOf = (design: ArtifactDesign, flow: string | null) =>
  design.flows.find((each) => each.id === flow)?.steps;

/** The step before this one, which Back uses when nothing was visited. */
export function previousStep(design: ArtifactDesign, state: Play) {
  const visited = state.history.at(-1);
  if (visited) return visited;
  const steps = stepsOf(design, state.flow) ?? [];
  const at = steps.indexOf(state.selected);
  // A flow that shows a screen twice does not say which time this is.
  return at > 0 && at === steps.lastIndexOf(state.selected)
    ? steps[at - 1]
    : undefined;
}

export function playReducer(design: ArtifactDesign) {
  const first = (flow: string | null) =>
    stepsOf(design, flow)?.[0] ?? design.screens[0]?.id ?? "";
  return (state: Play | null, action: PlayAction): Play | null => {
    if (action.type === "play") {
      const flow = action.from
        ? flowFor(design, action.from, action.flow)
        : (action.flow ?? design.flows[0]?.id ?? null);
      return {
        selected: action.from ?? first(flow),
        flow,
        history: [],
        command: 0,
        run: (state?.run ?? 0) + 1,
      };
    }
    if (!state) return state;
    switch (action.type) {
      case "stop":
        return null;
      case "flow":
        return {
          ...state,
          flow: action.id,
          selected: first(action.id),
          history: [],
          command: state.command + 1,
        };
      case "back": {
        const previous = previousStep(design, state);
        if (!previous) return state;
        return {
          ...state,
          selected: previous,
          flow: flowFor(design, previous, state.flow),
          history: state.history.slice(0, -1),
          command: state.command + 1,
        };
      }
      case "restart":
        return {
          ...state,
          selected: first(state.flow),
          history: [],
          run: state.run + 1,
        };
      case "reached":
        if (action.id === state.selected) return state;
        return {
          ...state,
          selected: action.id,
          flow: flowFor(design, action.id, state.flow),
          history: [...state.history, state.selected],
        };
    }
  };
}
