import type { ViewerPlace } from "./viewer-place";

const KEY = "ticketd:artifact-places";
/** The Artifacts remembered; the ones left longest ago are forgotten first. */
const KEPT = 100;
/** The places of all of them: a deck or sheet keeps one for each version. */
const MOST_ENTRIES = 300;

/**
 * Where a Design was left: one for each Artifact, so a newer version opens at
 * the same place. Stored only on this computer.
 */
export type DesignLastPlace = {
  version: string;
  /** That version was the newest then, so a newer one opens in its place. */
  latest: boolean;
  page?: string | undefined;
  /** The screen or state the person was at; absent for all screens. */
  screen?: string | undefined;
  /** The canvas point in the middle of the window, and the zoom. */
  view?: { x: number; y: number; z: number } | undefined;
};

function read(): [string, unknown][] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(value)
      ? value.filter(
          (each): each is [string, unknown] =>
            Array.isArray(each) && typeof each[0] === "string",
        )
      : [];
  } catch {
    // Without local storage every version opens at its start.
    return [];
  }
}

/** Puts a place first and forgets the Artifacts left longest ago. */
function keep(key: string, place: unknown) {
  const artifacts = new Set<string>();
  const entries = [
    [key, place] as [string, unknown],
    ...read().filter(([each]) => each !== key),
  ]
    .filter(([each]) => {
      const id = each.split("~")[0]!;
      if (artifacts.has(id)) return true;
      if (artifacts.size === KEPT) return false;
      artifacts.add(id);
      return true;
    })
    .slice(0, MOST_ENTRIES);
  try {
    localStorage.setItem(KEY, JSON.stringify(entries));
  } catch {
    // The place is a convenience; reading goes on without it.
  }
}

const found = (key: string) => read().find(([each]) => each === key)?.[1];

const keyOf = (artifactId: string, versionId: string) =>
  `${artifactId}~${versionId}`;

/** The slide or range this exact version was left at on this computer. */
export const lastPlace = (artifactId: string, versionId: string) =>
  found(keyOf(artifactId, versionId)) as ViewerPlace | undefined;

export function keepPlace(
  artifactId: string,
  versionId: string,
  place: ViewerPlace,
) {
  // A Design is kept for its Artifact, below.
  if (place.kind === "screen" || place.kind === "all") return;
  keep(keyOf(artifactId, versionId), place);
}

const text = (value: unknown) =>
  typeof value === "string" ? value : undefined;

/** Where this Design was left; what an older ticketd stored or broke is dropped. */
export function lastDesignPlace(
  artifactId: string,
): DesignLastPlace | undefined {
  const value = found(artifactId) as Partial<DesignLastPlace> | undefined;
  if (typeof value?.version !== "string") return undefined;
  const view = value.view;
  return {
    version: value.version,
    latest: value.latest !== false,
    page: text(value.page),
    screen: text(value.screen),
    view:
      view &&
      [view.x, view.y, view.z].every((each) => Number.isFinite(each)) &&
      view.z > 0
        ? { x: view.x, y: view.y, z: view.z }
        : undefined,
  };
}

export function keepDesignPlace(artifactId: string, place: DesignLastPlace) {
  keep(artifactId, place);
}

/** The next opening shows the newest version, at the place left before. */
export function followNewest(artifactId: string) {
  const left = lastDesignPlace(artifactId);
  if (left && !left.latest) keep(artifactId, { ...left, latest: true });
}
