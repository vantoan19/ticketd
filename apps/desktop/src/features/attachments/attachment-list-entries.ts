import type {
  AttachmentBrowseRow,
  AttachmentCurrentStack,
  AttachmentHome,
} from "@/lib/api/attachments";

export type AttachmentStack = {
  id: string;
  source: AttachmentHome | { kind: "plan"; id: string; title: string };
} & (
  | { files: readonly AttachmentBrowseRow[]; compact?: undefined }
  | {
      thumbnails: readonly AttachmentBrowseRow[];
      compact: AttachmentCurrentStack & { unread: boolean; filtered: boolean };
    }
);

export type AttachmentListEntry = AttachmentBrowseRow | AttachmentStack;

/** Keep single files in place and a stack at the position of its first file. */
export function attachmentListEntries(
  rows: readonly AttachmentBrowseRow[],
  scope: string,
  compactStacks: readonly NonNullable<AttachmentStack["compact"]>[] = [],
): AttachmentListEntry[] {
  const stacks = new Map<
    string,
    {
      source: AttachmentHome;
      files: AttachmentBrowseRow[];
      compact?: NonNullable<AttachmentStack["compact"]>;
    }
  >();
  const stackId = (home: AttachmentHome) =>
    `stack:${scope}:${home.kind}:${home.id}`;
  for (const compact of compactStacks)
    stacks.set(stackId(compact.source), {
      source: compact.source,
      files: [],
      compact,
    });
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
    if (id && stack && (stack.compact || stack.files.length >= 4)) {
      if (stack.files[0] === row)
        entries.push(
          stack.compact
            ? {
                id,
                source: stack.source,
                compact: stack.compact,
                thumbnails: stack.files,
              }
            : { id, source: stack.source, files: stack.files },
        );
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
  renderedMembers?: ReadonlyMap<string, readonly string[]>,
): string[] {
  return entries.flatMap((entry) =>
    "id" in entry
      ? [
          entry.id,
          ...(isOpen(entry.id, false)
            ? entry.compact
              ? (renderedMembers?.get(entry.id) ?? [])
              : attachmentStackIds(entry)
            : []),
        ]
      : [entry.attachment.id],
  );
}

export function attachmentStackIds(stack: AttachmentStack): readonly string[] {
  return stack.compact
    ? stack.compact.members.map(({ id }) => id)
    : stack.files.map(({ attachment }) => attachment.id);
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

export function localAttachmentIds(
  rows: readonly Pick<AttachmentBrowseRow, "attachment">[],
): string[] {
  return rows
    .filter(({ attachment }) => attachment.kind === "local_snapshot")
    .map(({ attachment }) => attachment.id);
}

/** The native navigator has already chosen and ordered compact stack stills. */
export function attachmentStackThumbnails(stack: AttachmentStack) {
  return stack.compact ? stack.thumbnails : stackThumbnailFiles(stack.files);
}

/** Folded stacks only read the Files that can supply their stills. */
export function attachmentEntryAvailabilityIds(
  entries: readonly AttachmentListEntry[],
  isOpen: (id: string, defaultOpen: boolean) => boolean,
): string[] {
  return entries.flatMap((entry) => {
    if (!("id" in entry)) return localAttachmentIds([entry]);
    if (!isOpen(entry.id, false))
      return localAttachmentIds(attachmentStackThumbnails(entry));
    return entry.compact
      ? entry.compact.members.filter(({ local }) => local).map(({ id }) => id)
      : localAttachmentIds(entry.files);
  });
}
