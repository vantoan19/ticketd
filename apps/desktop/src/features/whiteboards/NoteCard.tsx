import { Fragment } from "react";
import { cn } from "cn";
import { useInlineImage } from "@/features/markdown/use-inline-image";
import type { Note } from "./api";
import { noteBlocks, type Picture, type Run } from "./note-blocks";

const RUN_TAGS = { text: null, bold: "b", link: "u", code: "code" } as const;

function runs(line: readonly Run[]) {
  return line.map((run, index) => {
    const Tag = RUN_TAGS[run.kind];
    return Tag ? (
      <Tag key={index}>{run.text}</Tag>
    ) : (
      <Fragment key={index}>{run.text}</Fragment>
    );
  });
}

function NotePicture({ picture, solo }: { picture: Picture; solo: boolean }) {
  const { url } = useInlineImage(picture.uri);
  return url ? (
    <img
      className={cn("wb-shot", solo && "wb-shot-solo")}
      src={url}
      alt={picture.alt}
    />
  ) : (
    // The picture's place while it loads or when this device does not hold it.
    <span className={cn("wb-shot", solo && "wb-shot-solo")}>{picture.alt}</span>
  );
}

/** A note on Scratchpad's desk. Notes are moved and edited on the board. */
export function NoteCard({
  note,
  selected,
}: {
  note: Note;
  selected: boolean;
}) {
  const { pictures, blocks } = noteBlocks(note.body);
  return (
    <article
      className="wb-note"
      data-color={note.color ?? undefined}
      data-selected={selected || undefined}
      aria-current={selected || undefined}
      style={{ left: note.x, top: note.y, width: note.width }}
    >
      {pictures.map((picture, index) => (
        <NotePicture
          key={index}
          picture={picture}
          solo={!blocks.length && pictures.length === 1}
        />
      ))}
      <div className="wb-md">
        {blocks.map((block, index) => (
          <div key={index} className={`wb-${block.kind}`}>
            {runs(block.runs)}
          </div>
        ))}
      </div>
    </article>
  );
}
