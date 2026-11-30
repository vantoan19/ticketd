type TagSection<T> = { key: string; label: string; tag?: string; items: T[] };
type Tagged = { tags?: readonly string[] | undefined };

export function groupLibraryRows<T extends Tagged>(
  rows: readonly T[],
  identity: (row: T) => string,
  tagOrder: readonly string[],
) {
  const seen = new Set<string>();
  const byTag = new Map<string, T[]>();
  const untagged: T[] = [];
  for (const row of rows) {
    const id = identity(row);
    if (seen.has(id)) continue;
    seen.add(id);
    if (!row.tags?.length) untagged.push(row);
    for (const tag of row.tags ?? []) {
      const items = byTag.get(tag);
      if (items) items.push(row);
      else byTag.set(tag, [row]);
    }
  }
  const groups: TagSection<T>[] = [
    ...new Set([...tagOrder, ...byTag.keys()]),
  ].flatMap((tag) => {
    const items = byTag.get(tag);
    return items ? [{ key: `tag:${tag}`, label: tag, tag, items }] : [];
  });
  return {
    total: seen.size,
    groups: untagged.length
      ? [...groups, { key: "untagged", label: "Untagged", items: untagged }]
      : groups,
  };
}

export function tagOccurrence(section: string, id: string) {
  return JSON.stringify([section, id]);
}
