/** "Today", "Yesterday", then the weekday and date, by the local calendar. */
export function dayLabel(timestamp: string, now = Date.now()): string {
  const then = new Date(timestamp);
  const today = new Date(now);
  const yesterday = new Date(today);
  yesterday.setDate(today.getDate() - 1);
  if (then.toDateString() === today.toDateString()) return "Today";
  if (then.toDateString() === yesterday.toDateString()) return "Yesterday";
  return then.toLocaleDateString("en-GB", {
    weekday: "long",
    day: "numeric",
    month: "long",
  });
}

export type DayHeading = { label: string; count: number };

/** The update each new day starts at, keyed by its id. The first day has none. */
export function dayHeadings(
  updates: ReadonlyArray<{ id: string; reported_at: string }>,
  now = Date.now(),
): Map<string, DayHeading> {
  const headings = new Map<string, DayHeading>();
  const counts = new Map<string, number>();
  const labels = updates.map(({ reported_at }) => dayLabel(reported_at, now));
  for (const label of labels) counts.set(label, (counts.get(label) ?? 0) + 1);
  updates.forEach(({ id }, index) => {
    const label = labels[index]!;
    if (index > 0 && label !== labels[index - 1])
      headings.set(id, { label, count: counts.get(label)! });
  });
  return headings;
}
