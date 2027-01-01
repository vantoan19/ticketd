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
  openView,
  openZoom,
  showRect,
  zoomTo,
  type Size,
  type View,
} from "./camera";

/** How long a long move takes, on the app's own spring. */
const FLIGHT_MS = 562;
/** Longer without a move, and the view counts as at rest. */
const REST_MS = 120;

export type Camera = ReturnType<typeof useCamera>;

type Spot = { view: View; here: string | null };
type Watcher = (view: View, moving: boolean) => void;

const calm = () =>
  window.matchMedia("(prefers-reduced-motion: reduce)").matches ||
  typeof requestAnimationFrame !== "function";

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
  const flight = useRef(0);
  /** The screen you were at that another version did not have. */
  const missed = useRef<string | null>(null);
  const scene = useRef({ screens, titles, size, panel, notes });
  useLayoutEffect(() => {
    scene.current = { screens, titles, size, panel, notes };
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
      if (!glide || !begin || calm()) return put(to, here);
      const ease = springEase();
      const since = performance.now();
      const step = () => {
        if (flight.current !== run) return;
        const t = (performance.now() - since) / FLIGHT_MS;
        put(t >= 1 ? to : between(begin, to, ease(t)), here);
        if (t < 1) requestAnimationFrame(step);
      };
      step();
    },
    [put],
  );

  const openScreen = useCallback(
    (id: string, glide = true) => {
      const { screens, size, panel } = scene.current;
      const target = screens.find((each) => each.id === id);
      if (!target) return;
      const now = current.current?.view;
      if (now && now.z < openZoom(screens, size))
        from.current = fitted.current ? null : now;
      fitted.current = false;
      fly(openView(target, size, screens, panel), id, glide);
    },
    [fly],
  );
  const fit = useCallback(
    (glide = true) => {
      const { screens, titles, size, panel, notes } = scene.current;
      from.current = null;
      fitted.current = true;
      fly(fitAll(screens, titles, size, panel, notes), null, glide);
    },
    [fly],
  );
  const allScreens = useCallback(() => {
    if (!from.current) return fit();
    fly(from.current, null);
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
  const zoomed = (factor: number, point?: { x: number; y: number }) => {
    const now = current.current?.view;
    if (!now) return null;
    const { screens, size } = scene.current;
    // Zooming into a screen remembers nothing: going back shows everything.
    const bar = openZoom(screens, size);
    const to = zoomTo(
      now,
      point ?? { x: size.width / 2, y: size.height / 2 },
      factor,
      screens,
      size,
    );
    if (now.z < bar && to.z >= bar) from.current = null;
    fitted.current = false;
    return to;
  };
  const zoomAt = (point: { x: number; y: number }, factor: number) => {
    const to = zoomed(factor, point);
    if (to) move(to);
  };
  const zoomBy = (factor: number) => {
    const to = zoomed(factor);
    if (to) fly(to, located(to, scene.current.screens, scene.current.size));
  };

  // The first view, and what you look at staying in sight when the room changes.
  const sized = useRef("");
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
    const key = `${size.width}x${size.height}`;
    const same = room.current === `${panel}\n${laid}`;
    room.current = `${panel}\n${laid}`;
    const now = current.current;
    if (now && before.version !== version && shownPage.current === page) {
      sized.current = key;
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
      put(kept, here);
      missed.current = here ? null : wanted;
      return;
    }
    if (!now || shownPage.current !== page) {
      shownPage.current = page;
      from.current = null;
      sized.current = key;
      const known = start && scene.current.screens.some((s) => s.id === start);
      if (known) openScreen(start, false);
      else fit(false);
    } else if (sized.current !== key) {
      sized.current = key;
      if (now.here) openScreen(now.here, false);
      else if (fitted.current) fit(false);
      else move(now.view);
    } else if (!same && fitted.current && !now.here) fit(false);
  }, [
    measured,
    size.width,
    size.height,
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
    flyTo,
    panBy,
    zoomAt,
    zoomBy,
    /** Back to all screens has somewhere to go. */
    canShowAll: () => !!current.current?.here || !fitted.current,
  };
}
