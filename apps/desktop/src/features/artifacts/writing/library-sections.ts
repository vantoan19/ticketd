import type { ArtifactLibraryAttempt } from "@/lib/api/artifact-attempts";
import type { ArtifactLibraryEntry } from "@/lib/api/artifacts";
import { startOfLocalDay } from "@/lib/format";

/** One row of the library: an Artifact, what is written for one, or both. */
export type LibraryRow = {
  key: string;
  entry: ArtifactLibraryEntry | null;
  /** Set when the row reads as the attempt: being written, not saved, or new. */
  attempt: ArtifactLibraryAttempt["attempt"] | null;
};

export type LibrarySection = {
  name: string;
  rows: LibraryRow[];
  /** The true number of rows, in a long library; absent where not all are loaded. */
  count?: number;
};

/** With more rows than this, the library groups and counts them more closely. */
export const isLongLibrary = (total: number) => total > 20;

const DAY = 86_400_000;

/**
 * A short library is Today and Earlier, and what is being written or was not
 * saved stands among the rest. A long one starts with those two as groups of
 * their own, splits the days finer and counts every group whose rows are all
 * loaded. An attempt that is only unfinished has a row while there is no
 * Artifact for it.
 */
export function librarySections({
  entries,
  attempts,
  byProject,
  total,
  more,
  now,
}: {
  entries: ArtifactLibraryEntry[];
  attempts: ArtifactLibraryAttempt[];
  byProject: boolean;
  /** Every row there is, loaded or not. */
  total: number;
  /** Entries remain to be loaded. */
  more: boolean;
  now: number;
}): LibrarySection[] {
  const long = isLongLibrary(total);
  const rowOf = ({ attempt, entry }: ArtifactLibraryAttempt): LibraryRow => ({
    key: entry?.id ?? attempt.id,
    entry,
    attempt,
  });
  // Newest first as read; rows are added at the end as writing starts.
  const oldestFirst = [...attempts].reverse();
  const taken = new Set<string>();
  const group = (wanted: (each: ArtifactLibraryAttempt) => boolean) =>
    oldestFirst.filter(wanted).flatMap((each) => {
      const row = rowOf(each);
      if (taken.has(row.key)) return [];
      taken.add(row.key);
      return [row];
    });
  const writing = group(({ attempt }) => attempt.state === "writing");
  const unsaved = group(({ attempt }) => attempt.reason === "save_failed");

  const today = startOfLocalDay(new Date(now));
  const dayOf = (time: string) => {
    const at = new Date(time).getTime();
    if (at >= today) return "Today";
    if (!long) return "Earlier";
    const days = Math.round((today - startOfLocalDay(new Date(at))) / DAY);
    return days === 1 ? "Yesterday" : days < 7 ? "This week" : "Earlier";
  };
  const rest = [
    ...entries
      .filter((entry) => !taken.has(entry.id))
      .map((entry) => ({
        at: entry.changed_at,
        row: { key: entry.id, entry, attempt: null } as LibraryRow,
      })),
    ...attempts
      .filter(({ attempt, entry }) => !entry && !taken.has(attempt.id))
      .map((each) => ({ at: each.attempt.last_activity_at, row: rowOf(each) })),
    // By when it started, so progress never moves the row.
    ...(long ? [] : [...writing, ...unsaved]).map((row) => ({
      at: row.attempt!.started_at,
      row,
    })),
  ].sort((a, b) => b.at.localeCompare(a.at));
  const days = new Map<string, LibraryRow[]>();
  for (const { at, row } of rest) {
    const name = byProject
      ? (row.entry?.projects[0]?.name ?? "No project")
      : dayOf(at);
    days.set(name, [...(days.get(name) ?? []), row]);
  }

  if (!long) return [...days].map(([name, rows]) => ({ name, rows }));
  // Of the days only the last can have more to load; a Project always can.
  const whole = (index: number) =>
    !more || (!byProject && index < days.size - 1);
  return [
    { name: "Being written", rows: writing, count: writing.length },
    { name: "Not saved", rows: unsaved, count: unsaved.length },
    ...[...days].map(([name, rows], index) => ({
      name,
      rows,
      ...(whole(index) && { count: rows.length }),
    })),
  ].filter(({ rows }) => rows.length > 0);
}
