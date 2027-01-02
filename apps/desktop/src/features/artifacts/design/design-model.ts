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
  "ready" | "loading" | "writing" | "planned" | "missing" | "kept";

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

/** One place on the way through: a screen, and which step of which flow it is. */
export type Step = {
  id: string;
  /** Null while the screens are walked in reading order. */
  flow: string | null;
  /** Its step: a flow may show a screen twice, so it is never looked up again. */
  at: number;
};

/** Where a played prototype is. */
export type Play = Step & {
  /** The steps taken, which Back returns through. */
  trail: Step[];
  /** The page led to a place that is no screen. */
  away: boolean;
  /** Counts the moves the viewer asked for, which the played frame must follow. */
  command: number;
};

export type PlayAction =
  /** `from` is the screen you are at; `flow` the one asked for, "" for none. */
  | { type: "play"; from: string | null; flow: string | null }
  | { type: "stop" }
  | { type: "next" }
  | { type: "back" }
  | { type: "reached"; id: string }
  | { type: "away" };

/**
 * The screens Play walks: a flow's own steps, else all screens in reading
 * `order`.
 */
export function stepsOf(
  design: ArtifactDesign,
  flow: string | null,
  order: string[],
) {
  const named = design.flows.find((each) => each.id === flow)?.steps;
  if (!named) return order;
  const known = new Set(order);
  return named.filter((id) => known.has(id));
}

export function playReducer(design: ArtifactDesign, order: string[]) {
  const steps = (flow: string | null) => stepsOf(design, flow, order);
  const start = (from: string | null, asked: string | null): Step => {
    let flow =
      asked ??
      (from
        ? flowFor(design, from, null)
        : design.flows.length === 1
          ? design.flows[0]!.id
          : null);
    if (flow === "" || !steps(flow).length) flow = null;
    const found = from ? steps(flow).indexOf(from) : -1;
    const at = Math.max(0, found);
    return { id: steps(flow)[at] ?? "", flow, at };
  };
  return (state: Play | null, action: PlayAction): Play | null => {
    if (action.type === "play")
      return {
        ...start(action.from, action.flow),
        trail: [],
        away: false,
        command: 0,
      };
    if (!state || action.type === "stop") return null;
    const here: Step = { id: state.id, flow: state.flow, at: state.at };
    const way = steps(state.flow);
    const go = (step: Step, trail: Step[]) => ({
      ...step,
      trail,
      away: false,
      command: state.command + 1,
    });
    const nth = (index: number, flow = state.flow) => {
      const list = steps(flow);
      const at = (index + list.length) % list.length;
      return { id: list[at]!, flow, at };
    };
    switch (action.type) {
      case "next":
        return go(nth(state.at + 1), [...state.trail, here]);
      case "back":
        // From a place that is no screen, back is the screen last shown.
        if (state.away) return go(here, state.trail);
        return state.trail.length
          ? go(state.trail.at(-1)!, state.trail.slice(0, -1))
          : go(nth(state.at - 1), []);
      case "away":
        return { ...state, away: true };
      case "reached": {
        if (action.id === state.id) return { ...state, away: false };
        // The page moved itself: the bar follows, to the nearest such step.
        let at = [state.at + 1, state.at - 1].find((i) => way[i] === action.id);
        at ??= way.indexOf(action.id, state.at);
        if (at < 0) at = way.indexOf(action.id);
        let flow = state.flow;
        if (at < 0) {
          flow = flowFor(design, action.id, null);
          at = steps(flow).indexOf(action.id);
        }
        if (at < 0) return state;
        return {
          ...state,
          id: action.id,
          flow,
          at,
          trail: [...state.trail, here],
          away: false,
        };
      }
    }
  };
}
