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
  /** The true number of rows; absent where not all are loaded or none is counted. */
  count?: number;
};

/**
 * Being written and Not saved stand above the days, or the Projects. Every
 * other Artifact stays where it is, and so does an attempt that is only
 * unfinished: it has a row only while there is no Artifact for it.
 */
export function librarySections({
  entries,
  attempts,
  byProject,
  more,
  now,
}: {
  entries: ArtifactLibraryEntry[];
  attempts: ArtifactLibraryAttempt[];
  byProject: boolean;
  /** Entries remain to be loaded. */
  more: boolean;
  now: number;
}): LibrarySection[] {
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
  const dayOf = (time: string) =>
    new Date(time).getTime() >= today ? "Today" : "Earlier";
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
  ].sort((a, b) => b.at.localeCompare(a.at));
  const days = new Map<string, LibraryRow[]>();
  for (const { at, row } of rest) {
    const name = byProject
      ? (row.entry?.projects[0]?.name ?? "No project")
      : dayOf(at);
    days.set(name, [...(days.get(name) ?? []), row]);
  }

  const counted = writing.length + unsaved.length > 0;
  return [
    ...(
      [
        ["Being written", writing],
        ["Not saved", unsaved],
      ] as const
    ).flatMap(([name, rows]) =>
      rows.length ? [{ name, rows, count: rows.length }] : [],
    ),
    ...[...days].map(([name, rows], index) => ({
      name,
      rows,
      ...(counted && !(more && index === days.size - 1)
        ? { count: rows.length }
        : {}),
    })),
  ];
}
