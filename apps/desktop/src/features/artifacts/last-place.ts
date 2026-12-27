import type { ViewerPlace } from "./viewer-place";

const KEY = "ticketd:artifact-places";
/** The versions remembered; the ones left longest ago are forgotten first. */
const KEPT = 100;

function read(): [string, ViewerPlace][] {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(KEY) ?? "[]");
    return Array.isArray(value) ? (value as [string, ViewerPlace][]) : [];
  } catch {
    // Without local storage every version opens at its start.
    return [];
  }
}

const keyOf = (artifactId: string, versionId: string) =>
  `${artifactId}~${versionId}`;

/** The slide or range this exact version was left at on this computer. */
export const lastPlace = (artifactId: string, versionId: string) =>
  read().find(([key]) => key === keyOf(artifactId, versionId))?.[1];

export function keepPlace(
  artifactId: string,
  versionId: string,
  place: ViewerPlace,
) {
  // A Design opens on its overview.
  if (place.kind === "screen") return;
  const key = keyOf(artifactId, versionId);
  try {
    localStorage.setItem(
      KEY,
      JSON.stringify(
        [[key, place], ...read().filter(([each]) => each !== key)].slice(
          0,
          KEPT,
        ),
      ),
    );
  } catch {
    // The place is a convenience; reading goes on without it.
  }
}
