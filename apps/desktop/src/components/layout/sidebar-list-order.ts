/** Input is the accessible summaries for one record type, in source order. */
export function orderSidebarList<T extends { id: string }>(
  entries: readonly T[],
  pins: readonly string[],
  opened: Readonly<Record<string, number>>,
  active: string | null,
) {
  const unpinned = new Map<string, T>();
  for (const entry of entries) {
    if (!unpinned.has(entry.id)) unpinned.set(entry.id, entry);
  }

  const visible: T[] = [];
  for (const id of pins) {
    const entry = unpinned.get(id);
    if (entry) {
      visible.push(entry);
      unpinned.delete(id);
    }
  }

  const recent = [...unpinned.values()].sort(
    (a, b) => (opened[b.id] ?? 0) - (opened[a.id] ?? 0),
  );
  visible.push(...recent.slice(0, 5));
  const hidden = recent.slice(5).filter((entry) => {
    if (entry.id !== active) return true;
    visible.push(entry);
    return false;
  });
  return { visible, hidden };
}
