import { useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { IconButton } from "@/components/ui/icon-button";
import { useInlineImage } from "@/features/markdown/use-inline-image";
import { useRead } from "@/lib/workspace-reads";
import { attachments } from "@/lib/api/attachments";
import { useTextareaHash } from "./use-hash-tags";
import { RemovableTag, TagChips } from "./NoteTags";
import { noteTagsRead } from "./note-tags";
import type { NoteDraft } from "./use-note-draft";

/** What the sheet and the field at the bottom of Scratchpad share. */
export type Writing = {
  draft: NoteDraft;
  change: (patch: Partial<NoteDraft>) => void;
  empty: boolean;
  onAdd: () => void;
  onError: (message: string) => void;
};

/**
 * A textarea that grows with its text, plus the paperclip and pasted pictures.
 * The sheet and the field lay these parts out differently.
 */
function useWriting(
  { draft, change, empty, onAdd, onError }: Writing,
  input: React.RefObject<HTMLTextAreaElement | null>,
) {
  const picker = useRef<HTMLInputElement>(null);
  const [attaching, setAttaching] = useState(false);
  // Writing goes on after every button beside it.
  const focus = () => input.current?.focus({ preventScroll: true });
  // field-sizing is not in every webview yet.
  useLayoutEffect(() => {
    const element = input.current;
    if (!element) return;
    element.style.setProperty("height", "0");
    element.style.setProperty("height", `${element.scrollHeight}px`);
  });
  const attach = async (file: File) => {
    setAttaching(true);
    try {
      const attached = await attachments.upload(
        file,
        crypto.randomUUID(),
        () => {},
      );
      change({
        picture: { uri: await attachments.uri(attached.id), name: file.name },
      });
      focus();
    } catch (error) {
      onError(`Could not add the picture: ${String(error)}`);
    } finally {
      setAttaching(false);
    }
  };
  const known = useRead(noteTagsRead, null).value;
  const hash = useTextareaHash(input, {
    known,
    value: draft.text,
    tags: draft.tags,
    change,
  });
  const removeTag = (tag: string) => {
    change({ tags: draft.tags.filter((each) => each !== tag) });
    focus();
  };
  const removePicture = () => {
    change({ picture: null });
    focus();
  };
  const add = () => {
    onAdd();
    focus();
  };
  // An add while the picture is on its way would leave the picture behind.
  const blocked = empty || attaching;
  return {
    blocked,
    add,
    removeTag,
    removePicture,
    tagList: hash.list,
    textarea: {
      ref: input,
      rows: 1,
      value: draft.text,
      onChange: hash.onChange,
      onBlur: hash.close,
      onKeyDown: (event: React.KeyboardEvent<HTMLTextAreaElement>) => {
        if (hash.keyDown(event)) return;
        if (event.key === "Backspace" && !draft.text && draft.tags.length) {
          removeTag(draft.tags.at(-1)!);
          return;
        }
        if (event.key === "Escape") event.currentTarget.blur();
        if (
          event.key !== "Enter" ||
          event.shiftKey ||
          event.nativeEvent.isComposing
        )
          return;
        event.preventDefault();
        if (!blocked) onAdd();
      },
      onPaste: (event: React.ClipboardEvent) => {
        hash.onPaste();
        const file = [...event.clipboardData.files].find((item) =>
          item.type.startsWith("image/"),
        );
        if (!file) return;
        event.preventDefault();
        void attach(file);
      },
    },
    paperclip: (
      <>
        <input
          ref={picker}
          type="file"
          accept="image/*"
          hidden
          onChange={(event) => {
            const file = event.target.files?.[0];
            event.target.value = "";
            if (file) void attach(file);
          }}
        />
        <IconButton
          label="Attach an image"
          tooltipSide="top"
          type="button"
          size="icon-compact"
          onClick={() => picker.current?.click()}
        >
          <DesktopIcon name="Paperclip" />
        </IconButton>
      </>
    ),
  };
}

function Picture({
  uri,
  name,
  className,
  remove,
  alt,
  onRemove,
}: {
  uri: string;
  name: string;
  className: string;
  remove: string;
  /** For a picture without a name of its own. */
  alt: string;
  onRemove: () => void;
}) {
  const { url } = useInlineImage(uri);
  return (
    <span className={className}>
      {url ? <img src={url} alt={name || alt} /> : <span>{name}</span>}
      <button type="button" aria-label={remove} onClick={onRemove}>
        <DesktopIcon name="X" size={className === "wb-pic" ? 14 : 12} />
      </button>
    </span>
  );
}

function AddButton({
  blocked,
  onAdd,
}: {
  blocked: boolean;
  onAdd: () => void;
}) {
  return (
    <span className="wb-add">
      <Button size="compact" disabled={blocked} onClick={onAdd}>
        Add<kbd>↵</kbd>
      </Button>
    </span>
  );
}

/** The blank sheet on Scratchpad's card. */
export function Sheet({
  input,
  ...writing
}: Writing & { input: React.RefObject<HTMLTextAreaElement | null> }) {
  const {
    blocked,
    add,
    textarea,
    paperclip,
    tagList,
    removeTag,
    removePicture,
  } = useWriting(writing, input);
  const { picture } = writing.draft;
  return (
    // The whole sheet is paper to click on.
    <div
      className="wb-sheet"
      onClick={(event) => {
        if (event.target === event.currentTarget) input.current?.focus();
      }}
    >
      {picture && (
        <Picture
          className="wb-pic"
          {...picture}
          remove="Remove picture"
          alt="Picture to add"
          onRemove={removePicture}
        />
      )}
      <textarea
        {...textarea}
        data-note-writer=""
        aria-label="Write a note"
        placeholder="What’s on your mind?"
      />
      {tagList}
      <TagChips tags={writing.draft.tags} onRemove={removeTag} />
      <div className="wb-foot">
        {paperclip}
        <AddButton blocked={blocked} onAdd={add} />
      </div>
    </div>
  );
}

/** The field at the bottom of the open Scratchpad. */
export function BoardField({
  input,
  ...writing
}: Writing & { input: React.RefObject<HTMLTextAreaElement | null> }) {
  const {
    blocked,
    add,
    textarea,
    paperclip,
    tagList,
    removeTag,
    removePicture,
  } = useWriting(writing, input);
  const { picture } = writing.draft;
  return (
    <div className="wb-field">
      {picture && (
        <Picture
          className="wb-thumb"
          {...picture}
          remove="Remove image"
          alt="Image to add"
          onRemove={removePicture}
        />
      )}
      {writing.draft.tags.map((tag) => (
        <RemovableTag key={tag} tag={tag} onRemove={removeTag} />
      ))}
      <textarea
        {...textarea}
        data-note-writer=""
        aria-label="Add a note"
        placeholder="Add a note…"
      />
      {tagList}
      {paperclip}
      <AddButton blocked={blocked} onAdd={add} />
    </div>
  );
}
