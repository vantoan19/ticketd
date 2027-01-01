/**
 * The one owner of where the camera is and which screen the person is at.
 * Everything else asks it to open a screen, show all of them or fly somewhere.
 */
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import type { PlacedNote, PlacedScreen, PlacedTitle, Rect } from "./arrange";
import {
  between,
  fitAll,
  keepInSight,
  located,
  middleOf,
  openView,
  openZoom,
  showRect,
  viewOf,
  zoomTo,
  type Middle,
  type Size,
  type View,
  visible,
} from "./camera";

/** How long a long move takes, on the app's own spring. */
const FLIGHT_MS = 562;
/** Longer without a move, and the view counts as at rest. */
const REST_MS = 120;
/** Zoom steps closer together than this, with no other move between, are one zoom. */
const ONE_ZOOM_MS = 600;

export type Camera = ReturnType<typeof useCamera>;

type Spot = { view: View; here: string | null };
export type Watcher = (view: View, moving: boolean) => void;

/** The view, moved back where it would show no screen at all. */
const inSight = (view: View, screens: PlacedScreen[], size: Size) =>
  visible(view, screens, size, 0).size
    ? view
    : keepInSight(view, screens, size);

const calm = () =>
  window.matchMedia("(prefers-reduced-motion: reduce)").matches ||
  typeof requestAnimationFrame !== "function";

const same = (a: View, b: View) =>
  Math.abs(a.x - b.x) < 1 &&
  Math.abs(a.y - b.y) < 1 &&
  Math.abs(a.z - b.z) < 0.001;

function springEase() {
  const points = (
    getComputedStyle(document.documentElement)
      .getPropertyValue("--spring-travel")
      .match(/[\d.]+/g) ?? ["0", "1"]
  ).map(Number);
  return (t: number) => {
    const at = Math.min(1, Math.max(0, t)) * (points.length - 1);
    const i = Math.floor(at);
    const from = points[i] ?? 1;
    return from + ((points[i + 1] ?? 1) - from) * (at - i);
  };
}

export function useCamera(
  screens: PlacedScreen[],
  titles: PlacedTitle[],
  size: Size,
  /** The screen a link names, which the canvas opens at. */
  start: string | null,
  /** The room a panel at the right takes, which the screens shown keep out of. */
  panel: number,
  notes: PlacedNote[] = [],
  /** A change of page starts the view anew. */
  page = "",
  /** Another saved version of the same Design keeps the view. */
  version?: string,
  {
    resume,
    still = false,
  }: {
    /** Where the person was; the first view, when no screen is named. */
    resume?: Middle | undefined;
    /** A picture of the canvas: it shows everything, with no room for tools. */
    still?: boolean;
  } = {},
) {
  const measured = size.width > 0 && size.height > 0;
  const [here, setHere] = useState<string | null>(null);
  const [rest, setRest] = useState<View | null>(null);
  /** The view as it is now. A move changes this and draws nothing anew. */
  const current = useRef<Spot | null>(null);
  const settled = useRef<View | null>(null);
  const resting = useRef<ReturnType<typeof setTimeout>>(undefined);
  const watchers = useRef(new Set<Watcher>());
  /** Where "all screens" returns to; null fits everything. */
  const from = useRef<View | null>(null);
  const fitted = useRef(true);
  /** The zoom under way: where it began (null: everything was shown). */
  const zooming = useRef({ from: null as View | null, flight: -1, at: 0 });
  const flight = useRef(0);
  /** A move the app makes is under way. */
  const flying = useRef<View | null>(null);
  /** The screen you were at that another version did not have. */
  const missed = useRef<string | null>(null);
  const scene = useRef({ screens, titles, size, panel, notes, still });
  useLayoutEffect(() => {
    scene.current = { screens, titles, size, panel, notes, still };
  });

  const tell = useCallback((watcher: Watcher) => {
    const view = current.current?.view;
    if (view) watcher(view, view !== settled.current);
  }, []);
  const settle = useCallback(
    (view: View) => {
      settled.current = view;
      setRest(view);
      watchers.current.forEach(tell);
    },
    [tell],
  );
  const put = useCallback(
    (view: View, here: string | null) => {
      current.current = { view, here };
      setHere(here);
      clearTimeout(resting.current);
      // The first view counts as at rest at once.
      if (!settled.current) return settle(view);
      watchers.current.forEach(tell);
      resting.current = setTimeout(() => settle(view), REST_MS);
    },
    [settle, tell],
  );
  /** Told the view now, and then of every move and of coming to rest. */
  const watch = useCallback(
    (watcher: Watcher) => {
      watchers.current.add(watcher);
      tell(watcher);
      return () => void watchers.current.delete(watcher);
    },
    [tell],
  );
  const viewNow = useCallback(() => current.current?.view ?? null, []);
  /** A move by hand: what you are at follows what you see. */
  const move = useCallback(
    (view: View) => {
      flight.current += 1;
      flying.current = null;
      missed.current = null;
      const { screens, size } = scene.current;
      put(view, located(view, screens, size));
    },
    [put],
  );
  /** A move the app makes: you are at its end from the first frame. */
  const fly = useCallback(
    (to: View, here: string | null, glide = true) => {
      const run = ++flight.current;
      missed.current = null;
      const begin = current.current?.view;
      flying.current = glide && begin && !calm() ? to : null;
      if (!begin || !flying.current) return put(to, here);
      const ease = springEase();
      const since = performance.now();
      const step = () => {
        if (flight.current !== run) return;
        const t = (performance.now() - since) / FLIGHT_MS;
        put(t >= 1 ? to : between(begin, to, ease(t)), here);
        if (t < 1) requestAnimationFrame(step);
        else flying.current = null;
      };
      step();
    },
    [put],
  );

  const openScreen = useCallback(
    /** `room` is what a panel takes that is still there when the view arrives. */
    (id: string, glide = true, room = scene.current.panel) => {
      const { screens, size } = scene.current;
      const target = screens.find((each) => each.id === id);
      if (!target) return;
      const now = current.current?.view;
      if (now && now.z < openZoom(screens, size))
        from.current = fitted.current ? null : now;
      fitted.current = false;
      fly(openView(target, size, screens, room), id, glide);
    },
    [fly],
  );
  const fit = useCallback(
    (glide = true) => {
      const { screens, titles, size, panel, notes, still } = scene.current;
      from.current = null;
      fitted.current = true;
      fly(fitAll(screens, titles, size, panel, notes, still), null, glide);
    },
    [fly],
  );
  const allScreens = useCallback(() => {
    if (!from.current) return fit();
    // The screens may stand elsewhere, and the room differ, since it was left.
    const { screens, size } = scene.current;
    fly(inSight(from.current, screens, size), null);
  }, [fit, fly]);
  const flyTo = useCallback(
    (rect: Rect) => {
      const { size } = scene.current;
      fitted.current = false;
      fly(showRect(rect, size), null);
    },
    [fly],
  );
  const panBy = useCallback(
    (dx: number, dy: number) => {
      const now = current.current?.view;
      if (!now) return;
      const { screens, size } = scene.current;
      fitted.current = false;
      move(
        keepInSight({ x: now.x + dx, y: now.y + dy, z: now.z }, screens, size),
      );
    },
    [move],
  );
  /** Brings a screen into sight without zooming, as when the keys reach it. */
  const reveal = useCallback(
    (id: string) => {
      const { screens, size } = scene.current;
      const target = screens.find((each) => each.id === id);
      const now = current.current?.view;
      if (!target || !now || visible(now, [target], size, 0).has(id)) return;
      fitted.current = false;
      const middle = {
        x: target.x + target.width / 2,
        y: target.y + target.height / 2,
        z: now.z,
      };
      fly(viewOf(middle, size, screens), located(now, screens, size));
    },
    [fly],
  );
  /**
   * The place to come back to. Absent while everything is shown, and at a screen
   * as it opens: that one is fitted anew to the room it comes back to.
   */
  const place = useCallback(() => {
    const now = current.current;
    const { screens, size, panel } = scene.current;
    if (!now || (fitted.current && !now.here)) return undefined;
    // Review can replace the board partway through a pan or zoom.
    const view = flying.current ?? now.view;
    const screen = screens.find((each) => each.id === now.here);
    if (screen && same(view, openView(screen, size, screens, panel)))
      return undefined;
    return middleOf(view, size);
  }, []);
  const zoomed = (factor: number, point?: { x: number; y: number }) => {
    const now = current.current?.view;
    if (!now) return null;
    const { screens, size } = scene.current;
    const last = zooming.current;
    if (
      last.flight !== flight.current ||
      performance.now() - last.at > ONE_ZOOM_MS
    )
      zooming.current = { ...last, from: fitted.current ? null : now };
    const bar = openZoom(screens, size);
    const to = zoomTo(
      now,
      point ?? { x: size.width / 2, y: size.height / 2 },
      factor,
      screens,
      size,
    );
    // Going back from a screen leads to where the zoom into it began.
    const began = zooming.current.from;
    if (now.z < bar && to.z >= bar && (!began || began.z < bar))
      from.current = began;
    fitted.current = false;
    return to;
  };
  /** Notes that this move was a step of the zoom. */
  const stepped = () => {
    zooming.current.flight = flight.current;
    zooming.current.at = performance.now();
  };
  const zoomAt = (point: { x: number; y: number }, factor: number) => {
    const to = zoomed(factor, point);
    if (!to) return;
    move(to);
    stepped();
  };
  const zoomBy = (factor: number) => {
    const to = zoomed(factor);
    if (!to) return;
    fly(to, located(to, scene.current.screens, scene.current.size));
    stepped();
  };

  // The first view, and what you look at staying in the middle when the room
  // changes.
  const sized = useRef<Size>({ width: 0, height: 0 });
  const shownPage = useRef(page);
  // Which screens, not where: arranging one by hand does not move the view.
  const laid = screens
    .map((each) => each.id)
    .sort()
    .join("\n");
  const drawn = useRef({ version, screens });
  // What was last fitted: a screen moved by hand is not fitted again.
  const room = useRef("");
  useLayoutEffect(() => {
    const before = drawn.current;
    drawn.current = { version, screens };
    if (!measured) return;
    const was = sized.current;
    // What stands on the canvas changes the room as much as its own size does.
    const resized =
      was.width !== size.width ||
      was.height !== size.height ||
      was.talking !== size.talking ||
      was.noticed !== size.noticed;
    const sameRoom = room.current === `${panel}\n${laid}`;
    room.current = `${panel}\n${laid}`;
    const now = current.current;
    if (now && before.version !== version && shownPage.current === page) {
      sized.current = size;
      // Where each version put its screens may differ: hold on to the one in
      // front of you, so that it does not move on the glass.
      const { view } = now;
      const middle = (size.width / 2 - view.x) / view.z;
      const center = (each: PlacedScreen) => each.x + each.width / 2;
      const at = new Map(screens.map((each) => [each.id, each]));
      const held = before.screens
        .filter((each) => at.has(each.id))
        .sort(
          (a, b) =>
            Number(b.id === now.here) - Number(a.id === now.here) ||
            Math.abs(center(a) - middle) - Math.abs(center(b) - middle),
        )[0];
      const to = held && at.get(held.id)!;
      const kept = to
        ? {
            x: view.x + (held.x - to.x) * view.z,
            y: view.y + (held.y - to.y) * view.z,
            z: view.z,
          }
        : view;
      const wanted = now.here ?? missed.current;
      const here = wanted && at.has(wanted) ? wanted : null;
      flight.current += 1;
      const under = flying.current;
      flying.current = null;
      put(inSight(kept, screens, size), here);
      missed.current = here ? null : wanted;
      // A click's way to its screen goes on, to where the screen stands now.
      if (under && here) openScreen(here);
      else if (under && fitted.current) fit();
      return;
    }
    if (!now || shownPage.current !== page) {
      shownPage.current = page;
      from.current = null;
      sized.current = size;
      const { screens } = scene.current;
      const known = start && screens.some((s) => s.id === start);
      if (!now && resume && (!start || known)) {
        const view = viewOf(resume, size, screens);
        fitted.current = false;
        put(view, start ?? located(view, screens, size));
      } else if (known) openScreen(start, false);
      else fit(false);
    } else if (resized) {
      sized.current = size;
      if (now.here) openScreen(now.here, false);
      else if (fitted.current) fit(false);
      else {
        const view = {
          ...now.view,
          x: now.view.x + (size.width - was.width) / 2,
          y: now.view.y + (size.height - was.height) / 2,
        };
        move(inSight(view, screens, size));
      }
    } else if (!sameRoom && fitted.current && !now.here) fit(false);
    else {
      // The same version arranged anew, as by work under way or a draft: the
      // screen you are at stays where it stands on the glass. One screen that
      // moves alone was moved by hand, and the view stays.
      const at = new Map(screens.map((each) => [each.id, each]));
      const moved = before.screens.filter((each) => {
        const to = at.get(each.id);
        return to && (to.x !== each.x || to.y !== each.y);
      });
      const open = now.here ? at.get(now.here) : undefined;
      const held =
        moved.length > 1
          ? moved.find((each) => each.id === now.here)
          : undefined;
      if (open && held) {
        const { view } = now;
        flight.current += 1;
        const under = flying.current;
        flying.current = null;
        if (under) openScreen(open.id, false);
        else
          put(
            {
              x: view.x + (held.x - open.x) * view.z,
              y: view.y + (held.y - open.y) * view.z,
              z: view.z,
            },
            open.id,
          );
      } else if (open && !visible(now.view, [open], size, 0).size)
        openScreen(open.id, false);
      else {
        const view = inSight(now.view, screens, size);
        if (view !== now.view) move(view);
      }
    }
  }, [
    measured,
    size,
    panel,
    laid,
    page,
    version,
    screens,
    start,
    openScreen,
    fit,
    move,
    put,
    resume,
  ]);

  useEffect(
    () => () => {
      flight.current += 1;
      clearTimeout(resting.current);
    },
    [],
  );

  return {
    watch,
    viewNow,
    /** The view once it has stopped moving, for what is costly to change. */
    rest,
    here,
    openScreen,
    allScreens,
    fit,
    reveal,
    place,
    flyTo,
    panBy,
    zoomAt,
    zoomBy,
    /** Back to all screens has somewhere to go. */
    canShowAll: () => !!current.current?.here || !fitted.current,
  };
}
