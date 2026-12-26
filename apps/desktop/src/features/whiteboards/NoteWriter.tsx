import { LazyMarkdownEditor } from "@/features/markdown/LazyMarkdownEditor";
import { NotePictures } from "./NoteCard";

/** What a note being written shows: its pictures, then the app's Markdown editor. */
export function NoteWriter({
  pictures,
  text,
  onChange,
  onDone,
}: {
  pictures: string;
  text: string;
  onChange: (text: string) => void;
  onDone: () => void;
}) {
  return (
    <>
      <NotePictures markdown={pictures} />
      {/* The canvas keeps its own drag and wheel off the text. */}
      <div
        className="wb-writer nodrag nopan nowheel"
        onKeyDown={(event) => {
          if (event.key !== "Enter" || !(event.metaKey || event.ctrlKey))
            return;
          event.preventDefault();
          event.stopPropagation();
          onDone();
        }}
      >
        <LazyMarkdownEditor
          value={text}
          onChange={onChange}
          label="Note text in Markdown"
          autoFocus
          controlsHidden
          showAttachmentButton={false}
          onEscape={onDone}
        />
      </div>
    </>
  );
}
