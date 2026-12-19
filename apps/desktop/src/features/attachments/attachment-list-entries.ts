import type {
  AttachmentBrowseRow,
  AttachmentHome,
} from "@/lib/api/attachments";

export type AttachmentStack = {
  id: string;
  source: AttachmentHome | { kind: "plan"; id: string; title: string };
  files: readonly AttachmentBrowseRow[];
};

export type AttachmentListEntry = AttachmentBrowseRow | AttachmentStack;

/** Keep single files in place and a stack at the position of its first file. */
export function attachmentListEntries(
  rows: readonly AttachmentBrowseRow[],
  scope: string,
): AttachmentListEntry[] {
  const stacks = new Map<
    string,
    { source: AttachmentHome; files: AttachmentBrowseRow[] }
  >();
  const stackId = (home: AttachmentHome) =>
    `stack:${scope}:${home.kind}:${home.id}`;
  for (const row of rows) {
    if (!row.home) continue;
    const id = stackId(row.home);
    const existing = stacks.get(id);
    if (existing) existing.files.push(row);
    else stacks.set(id, { source: row.home, files: [row] });
  }
  const entries: AttachmentListEntry[] = [];
  for (const row of rows) {
    const id = row.home && stackId(row.home);
    const stack = id ? stacks.get(id) : undefined;
    if (id && stack && stack.files.length >= 4) {
      if (stack.files[0] === row) entries.push({ id, ...stack });
    } else {
      entries.push(row);
    }
  }
  return entries;
}

/** Stack headers and any unfolded file rows share the same roving order. */
export function attachmentEntryIds(
  entries: readonly AttachmentListEntry[],
  isOpen: (id: string, defaultOpen: boolean) => boolean,
): string[] {
  return entries.flatMap((entry) =>
    "files" in entry
      ? [
          entry.id,
          ...(isOpen(entry.id, false)
            ? entry.files.map(({ attachment }) => attachment.id)
            : []),
        ]
      : [entry.attachment.id],
  );
}

/** Prefer image stills, keeping the original File order within each choice. */
export function stackThumbnailFiles(
  files: readonly AttachmentBrowseRow[],
): AttachmentBrowseRow[] {
  const images: AttachmentBrowseRow[] = [];
  const other: AttachmentBrowseRow[] = [];
  const limit = 3;
  for (const file of files) {
    if (file.family === "image") {
      images.push(file);
      if (images.length === limit) return images;
    } else if (other.length < limit) {
      other.push(file);
    }
  }
  return [...images, ...other.slice(0, limit - images.length)];
}

/** Folded stacks only read the Files that can supply their stills. */
export function attachmentEntryFiles(
  entries: readonly AttachmentListEntry[],
  isOpen: (id: string, defaultOpen: boolean) => boolean,
): AttachmentBrowseRow[] {
  return entries.flatMap((entry) =>
    "files" in entry
      ? isOpen(entry.id, false)
        ? entry.files
        : stackThumbnailFiles(entry.files)
      : [entry],
  );
}
