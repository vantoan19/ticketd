import { useState } from "react";
import { Button } from "@/components/ui/button";
import { AttachmentPreview } from "@/features/attachments/AttachmentPreview";
import { AttachmentThumbnail } from "@/features/attachments/AttachmentThumbnail";
import { fileType } from "@/features/attachments/file-words";
import { artifacts } from "@/lib/api/artifacts";
import { attachments, type Attachment } from "@/lib/api/attachments";
import type { TodayRow } from "@/lib/api/today";
import { read, useReadMany } from "@/lib/workspace-reads";

const ticketPictures = read({
  key: "today.ticket-pictures",
  call: async (reference: string) => {
    const files = await attachments.forTicket(reference);
    return files.filter(
      (file) => fileType(file.original_filename).family === "image",
    );
  },
  failure: "read ticket pictures",
});
const artifactPictures = read({
  key: "today.artifact-pictures",
  call: async (id: string) => {
    const artifact = await artifacts.open(id);
    return Promise.all(
      artifact.files
        .filter(
          (file) => !file.missing && fileType(file.filename).family === "image",
        )
        .map((file) => attachments.inspect(file.file_id)),
    );
  },
  failure: "read Artifact pictures",
});

export function TodayPictures({
  rows,
  completed = [],
  expanded = false,
}: {
  rows: TodayRow[];
  completed?: string[];
  expanded?: boolean;
}) {
  const [showAll, setShowAll] = useState(false);
  const visible = expanded || showAll;
  const [selected, setSelected] = useState<{
    file: Attachment;
    opener: HTMLElement;
  }>();
  const tickets = useReadMany(ticketPictures, [
    ...rows.flatMap(({ source }) =>
      source.reference && !source.missing && !source.trashed
        ? [source.reference]
        : [],
    ),
    ...completed,
  ]);
  const outputs = useReadMany(
    artifactPictures,
    rows.flatMap(({ todo, source }) =>
      todo.target.type === "record" &&
      todo.target.kind === "artifact" &&
      !source.missing
        ? [todo.target.id]
        : [],
    ),
  );
  const pictures = [
    ...new Map(
      [
        ...rows.flatMap(({ todo, source }) => {
          if (source.reference) return tickets.value(source.reference) ?? [];
          if (todo.target.type === "record" && todo.target.kind === "artifact")
            return outputs.value(todo.target.id) ?? [];
          return [];
        }),
        ...completed.flatMap((reference) => tickets.value(reference) ?? []),
      ].map((file) => [file.id, file]),
    ).values(),
  ];
  if (!pictures.length && !selected) return null;
  return (
    <div className="my-3">
      <ul aria-label="Pictures" className="today-pictures grid gap-2">
        {pictures.slice(0, visible ? pictures.length : 4).map((file) => (
          <li key={file.id}>
            <button
              type="button"
              className="block w-full rounded-md border border-border focus-visible:ring-2 focus-visible:ring-ring"
              aria-label={`Open ${file.display_name}`}
              onClick={(event) =>
                setSelected({ file, opener: event.currentTarget })
              }
            >
              <AttachmentThumbnail file={file} size="tile" />
            </button>
          </li>
        ))}
      </ul>
      {!expanded && pictures.length > 4 && (
        <Button
          variant="ghost"
          size="sm"
          aria-expanded={showAll}
          onClick={() => setShowAll(!showAll)}
        >
          {showAll
            ? "Show fewer pictures"
            : `Show ${pictures.length - 4} more pictures`}
        </Button>
      )}
      {selected && (
        <AttachmentPreview
          target={{ id: selected.file.id, initial: selected.file }}
          opener={selected.opener}
          onClose={() => setSelected(undefined)}
          browse={{
            files: pictures,
            onSelect: (file) => setSelected({ ...selected, file }),
          }}
        />
      )}
    </div>
  );
}
