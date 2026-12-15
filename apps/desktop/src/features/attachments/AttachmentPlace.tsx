import { useContext, useEffect, useState } from "react";
import { attachments, type Attachment } from "@/lib/api/attachments";
import {
  AttachmentPreview,
  type ReferenceReplacement,
} from "./AttachmentPreview";
import { AttachmentPlace, type PlaceFile } from "./attachment-place";

type Resolved = {
  uri: string;
  file: Awaited<ReturnType<typeof attachments.resolve>>;
  replace: PlaceFile["replace"];
};

function byteTarget(file: Resolved["file"]) {
  return file.kept_version ? `${file.id}~${file.kept_version.id}` : file.id;
}

/** Every file of the place, once each: a file linked twice counts once. */
async function resolveAll(listed: PlaceFile[]): Promise<Resolved[]> {
  const settled = await Promise.all(
    listed.map(async (entry) => {
      try {
        return { ...entry, file: await attachments.resolve(entry.uri) };
      } catch {
        return null;
      }
    }),
  );
  const seen = new Set<string>();
  const files: Resolved[] = [];
  for (const entry of settled) {
    if (!entry || seen.has(byteTarget(entry.file))) continue;
    seen.add(byteTarget(entry.file));
    files.push(entry);
  }
  return files;
}

/**
 * The viewer for a link, card or picture. When its text holds other files,
 * Previous and Next walk them in reading order; alone, the file opens by itself.
 */
export function PlacePreview({
  uri,
  onClose,
  onReplace,
}: {
  uri: string;
  onClose: () => void;
  onReplace?: ReferenceReplacement | undefined;
}) {
  const place = useContext(AttachmentPlace);
  const [listed] = useState(() => {
    const entries = place?.() ?? [];
    return entries.length > 1 && entries.some((entry) => entry.uri === uri)
      ? entries
      : [];
  });
  // Resolved before the viewer opens, so its header never gains arrows late.
  const [files, setFiles] = useState<Resolved[] | null>(
    listed.length ? null : [],
  );
  const [selected, setSelected] = useState<number>();
  useEffect(() => {
    if (!listed.length) return;
    let current = true;
    void resolveAll(listed).then((all) => current && setFiles(all));
    return () => {
      current = false;
    };
  }, [listed]);
  if (files === null) return null;
  const opened = files.findIndex((entry) => entry.uri === uri);
  const index = selected ?? opened;
  const shown = files[index];
  const target =
    shown && !shown.file.kept_version
      ? { id: shown.file.id, initial: shown.file }
      : { uri: shown?.uri ?? uri };
  return (
    <AttachmentPreview
      // One viewer for the whole walk: a step changes the target, not the viewer.
      target={target}
      browse={{
        files: files.map(({ file }): Attachment => ({
          ...file,
          id: byteTarget(file),
        })),
        index,
        onSelect: (_, next) => setSelected(next),
      }}
      onClose={onClose}
      onReplace={index === opened ? onReplace : shown?.replace}
    />
  );
}
