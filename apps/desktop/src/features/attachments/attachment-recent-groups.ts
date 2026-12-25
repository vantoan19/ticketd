import type { AttachmentBrowseRow } from "@/lib/api/attachments";
import { startOfLocalDay } from "@/lib/format";
import { attachmentListEntries } from "./attachment-list-entries";

export function attachmentRecentGroups(
  rows: readonly AttachmentBrowseRow[],
  startOfToday: number,
) {
  const today = new Date(startOfToday);
  const groups = new Map<number | null, AttachmentBrowseRow[]>();
  for (const row of rows) {
    const { added_at: addedAt } = row.attachment;
    const date = addedAt ? new Date(addedAt) : null;
    const day = date && Number.isFinite(+date) ? startOfLocalDay(date) : null;
    const group = groups.get(day);
    if (group) group.push(row);
    else groups.set(day, [row]);
  }
  return Array.from(groups, ([day, files]) => ({
    id: `recent:${day ?? "undated"}`,
    label: day === null ? "Date unknown" : recentDayLabel(new Date(day), today),
    count: files.length,
    entries: attachmentListEntries(files, `recent:${day ?? "undated"}`),
  }));
}

function recentDayLabel(date: Date, today: Date) {
  const daysAgo = Math.round(
    (startOfLocalDay(today) - startOfLocalDay(date)) / 86_400_000,
  );
  if (daysAgo === 0) return "Today";
  if (daysAgo > 0 && daysAgo < 7)
    return date.toLocaleDateString(undefined, { weekday: "long" });
  return date.toLocaleDateString(undefined, {
    day: "numeric",
    month: "short",
    ...(date.getFullYear() !== today.getFullYear() && { year: "numeric" }),
  });
}
