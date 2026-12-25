const finished = ["Done", "Canceled", "Duplicate"];

/** Open tickets first, the finished ones after them. */
export function openFirst<T extends { status: string }>(tickets: readonly T[]) {
  return [...tickets].sort(
    (a, b) =>
      Number(finished.includes(a.status)) - Number(finished.includes(b.status)),
  );
}
