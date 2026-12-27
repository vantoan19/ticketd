import { useRef } from "react";
import { LazyMarkdownEditor } from "@/features/markdown/LazyMarkdownEditor";
import type { EditorCaret } from "@/features/markdown/MarkdownEditor";
import { useRead } from "@/lib/workspace-reads";
import { useEditorHash } from "./use-hash-tags";
import { noteTagsRead } from "./note-tags";
import { NotePictures } from "./NoteCard";

/** What a note being written shows: its pictures, then the app's Markdown editor. */
export function NoteWriter({
  pictures,
  text,
  onChange,
  onDone,
  tags,
  onTag,
}: {
  pictures: string;
  text: string;
  onChange: (text: string) => void;
  onDone: () => void;
  tags: readonly string[];
  onTag: (tag: string) => void;
}) {
  const caret = useRef<EditorCaret>(null);
  const known = useRead(noteTagsRead, null).value;
  const hash = useEditorHash(known, tags, caret, onTag);
  return (
    <>
      <NotePictures markdown={pictures} />
      {/* The canvas keeps its own drag and wheel off the text. */}
      <div
        className="wb-writer nodrag nopan nowheel"
        onKeyDownCapture={hash.keyDown}
        onKeyDown={(event) => {
          if (event.key !== "Enter" || !(event.metaKey || event.ctrlKey))
            return;
          event.preventDefault();
          event.stopPropagation();
          onDone();
        }}
        onKeyUp={(event) => {
          if (event.ctrlKey || event.metaKey) return;
          if (event.key.length !== 1 && event.key !== "Backspace") return;
          const note = event.currentTarget.closest<HTMLElement>(".wb-note");
          if (note) hash.typedIn(note);
        }}
        onPaste={hash.close}
        onBlur={hash.close}
      >
        <LazyMarkdownEditor
          value={text}
          onChange={onChange}
          label="Note text in Markdown"
          autoFocus
          controlsHidden
          showAttachmentButton={false}
          onEscape={onDone}
          caretRef={caret}
        />
      </div>
      {hash.list}
    </>
  );
}
