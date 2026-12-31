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
};

/**
 * Whether there is a destination's page to draw: there, there but not in the
 * open preview yet, being written, still to be written, or never written.
 */
export type FrameState =
  "ready" | "loading" | "writing" | "planned" | "missing";

/** Beyond this many destinations the overview draws one lane per flow. */
const LARGE_DESIGN = 12;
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
      });
  }
  return found;
}

export const isLargeDesign = (design: ArtifactDesign) =>
  design.screens.length + design.states.length > LARGE_DESIGN;

/** The flow to show for a destination: the current one while it holds it. */
export function flowFor(
  design: ArtifactDesign,
  destination: string,
  current: string | null,
) {
  const holds = design.flows.filter((flow) => flow.steps.includes(destination));
  return (holds.find((flow) => flow.id === current) ?? holds[0])?.id ?? null;
}

/** The frames of the overview: a flow's steps, or a destination with its screen. */
export function shownSteps(
  design: ArtifactDesign,
  flow: string | null,
  selected: string,
) {
  const steps = design.flows.find((candidate) => candidate.id === flow)?.steps;
  if (steps) return steps;
  const state = design.states.find((candidate) => candidate.id === selected);
  if (state) return [state.screen, state.id];
  return design.screens.map((screen) => screen.id);
}

/** One lane per flow, then whatever no flow names. */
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

export type Selection = {
  selected: string;
  flow: string | null;
  focus: boolean;
  play: boolean;
  /** Where Back returns to while playing. */
  history: string[];
  /** Counts the moves the viewer asked for, which the played frame must follow. */
  command: number;
  /** Counts restarts, each of which loads a fresh frame. */
  run: number;
};

export type SelectionAction =
  | { type: "choose"; id: string; focus?: boolean }
  | { type: "flow"; id: string }
  | { type: "overview" }
  | { type: "focus" }
  | { type: "play" }
  | { type: "stop" }
  | { type: "back" }
  | { type: "restart" }
  | { type: "reached"; id: string };

export function initialSelection(design: ArtifactDesign): Selection {
  const flow = design.flows[0];
  const selected = flow?.steps[0] ?? design.screens[0]?.id ?? "";
  return {
    selected,
    flow: flow?.id ?? null,
    focus: false,
    play: false,
    history: [],
    command: 0,
    run: 0,
  };
}

/** The step before the selected one, which Back uses when nothing was visited. */
export function previousStep(design: ArtifactDesign, state: Selection) {
  const visited = state.history.at(-1);
  if (visited) return visited;
  const steps = design.flows.find((flow) => flow.id === state.flow)?.steps;
  const at = steps?.indexOf(state.selected) ?? -1;
  return at > 0 ? steps![at - 1] : undefined;
}

const firstStep = (design: ArtifactDesign, state: Selection) =>
  design.flows.find((flow) => flow.id === state.flow)?.steps[0] ??
  state.selected;

export function selectionReducer(design: ArtifactDesign) {
  return (state: Selection, action: SelectionAction): Selection => {
    switch (action.type) {
      case "choose":
        return {
          ...state,
          selected: action.id,
          flow: flowFor(design, action.id, state.flow),
          focus: action.focus ?? state.focus,
          history:
            state.play && action.id !== state.selected
              ? [...state.history, state.selected]
              : state.history,
          command: state.command + 1,
        };
      case "flow": {
        const flow = design.flows.find((item) => item.id === action.id);
        if (!flow) return state;
        const selected = state.play
          ? flow.steps[0]!
          : flow.steps.includes(state.selected)
            ? state.selected
            : flow.steps.at(-1)!;
        return {
          ...state,
          flow: flow.id,
          selected,
          history: [],
          command: state.command + 1,
        };
      }
      case "overview":
        return { ...state, focus: false, play: false };
      case "focus":
        return { ...state, focus: true, play: false };
      case "play": {
        const next = {
          ...state,
          play: true,
          history: [],
          command: state.command + 1,
          run: state.run + 1,
        };
        return state.focus
          ? next
          : { ...next, selected: firstStep(design, state) };
      }
      case "stop":
        return { ...state, play: false, focus: true, history: [] };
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
          selected: firstStep(design, state),
          history: [],
          run: state.run + 1,
        };
      case "reached":
        if (!state.play || action.id === state.selected) return state;
        return {
          ...state,
          selected: action.id,
          flow: flowFor(design, action.id, state.flow),
          history: [...state.history, state.selected],
        };
    }
  };
}

const clamp = (low: number, high: number, value: number) =>
  Math.min(high, Math.max(low, value));

export const ZOOM_STEP = 0.25;
export const clampZoom = (zoom: number) => clamp(0.5, 2.5, zoom);
const CONNECTOR = 36;
/** Below this mat width the overview shows one frame at a time and scrolls. */
const ROW_WIDTH = 560;

/** The scale that fits the shown frames into the mat, before zoom. */
export function fitScale({
  width,
  height,
  screen,
  count,
  map,
  play,
}: {
  width: number;
  height: number;
  screen: { width: number; height: number };
  count: number;
  /** The overview, as opposed to Focus and Play. */
  map: boolean;
  play: boolean;
}) {
  const row = map && width >= ROW_WIDTH;
  const connectors = row ? (count - 1) * CONNECTOR : 0;
  const frames = row ? count : 1;
  return clamp(
    0.2,
    map ? 1.08 : 1.25,
    Math.min(
      (width - connectors - (map ? 48 : 40)) / (frames * screen.width),
      (height - (map ? 124 : play ? 46 : 94)) / screen.height,
    ),
  );
}

/** The scale of a lane thumbnail: seven frames across, within readable limits. */
export const laneScale = (width: number, screenWidth: number) =>
  clamp(0.2, 0.3, (width - 48 - 120) / 7 / screenWidth);

/**
 * The grid that gives every screen of a Design being written its place: the
 * largest scale at which all fit without scrolling, and small windows scroll.
 */
export function placesFit({
  width,
  height,
  screen,
  count,
}: {
  width: number;
  height: number;
  screen: { width: number; height: number };
  count: number;
}) {
  const [best, columns] = [6, 4, 3, 2]
    .map((columns) => {
      const rows = Math.ceil(count / columns);
      return [
        Math.min(
          (width - 48 - (columns - 1) * 24) / columns / screen.width,
          (height - 120 - rows * 52) / rows / screen.height,
        ),
        columns,
      ] as const;
    })
    .sort((a, b) => b[0] - a[0])[0]!;
  if (best >= 0.2) return { columns, scale: Math.min(0.42, best) };
  const narrow = width > 620 ? 4 : width > 400 ? 3 : 2;
  return {
    columns: narrow,
    scale: (width - 48 - (narrow - 1) * 24) / narrow / screen.width,
  };
}
