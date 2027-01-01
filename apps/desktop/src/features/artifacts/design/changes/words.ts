/** The line's sentence about what a version changed. */
import type { Changes } from "./context";

const named = (titles: string[]) =>
  titles.length > 2 ? `${titles.length} screens` : titles.join(" and ");

export function changeWords({ changes, different, compared, unsure }: Changes) {
  const version = `v${changes.base_number}`;
  if (!changes.comparable) {
    const gone = `${version} can no longer be compared`;
    return changes.note ? `${changes.note} · ${gone}` : sentence(gone);
  }
  const removed = changes.removed.map(({ title }) => title);
  const added = different.filter(({ id }) => changes.added.includes(id));
  const changed = different.filter(({ id }) => !changes.added.includes(id));
  const parts = [
    changed.length && `Changed ${named(changed.map(({ title }) => title))}`,
    added.length && `added ${named(added.map(({ title }) => title))}`,
    removed.length && `removed ${named(removed)}`,
  ].filter(Boolean) as string[];
  // Only once every screen was compared may it say that none differs.
  const nothing =
    compared && !unsure && !parts.length
      ? `Nothing looks different from ${version}`
      : "";
  if (changes.note)
    return [
      changes.note,
      removed.length && `Removed ${named(removed)}`,
      nothing,
    ]
      .filter(Boolean)
      .join(" · ");
  if (parts.length) return sentence(parts.join(", "));
  if (nothing) return nothing;
  return compared
    ? `Some screens could not be compared with ${version}`
    : `Comparing with ${version}…`;
}

const sentence = (text: string) => text[0]!.toUpperCase() + text.slice(1);
