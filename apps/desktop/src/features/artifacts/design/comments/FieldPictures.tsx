/** The field's clip, and what is attached above the words. */
import { useRef } from "react";
import { IconButton } from "@/components/ui/icon-button";
import { AttachmentList } from "@/features/chats/AttachmentList";
import { Paperclip } from "@/lib/icons";
import type { useFieldPictures } from "./pictures";

type Pictures = ReturnType<typeof useFieldPictures>;

export function FieldPictures({
  pictures: { attachments, items },
  busy,
}: {
  pictures: Pictures;
  busy: boolean;
}) {
  return (
    <AttachmentList
      items={items}
      busy={busy}
      onRetry={(id) => attachments.retry(id)}
      onRemove={(id) => attachments.remove(new Set([id]))}
    />
  );
}

export function PictureClip({
  pictures: { attachments, linuxPicker },
  busy,
}: {
  pictures: Pictures;
  busy: boolean;
}) {
  const chooser = useRef<HTMLInputElement>(null);
  return (
    <>
      <input ref={linuxPicker} type="file" multiple hidden />
      <input
        ref={chooser}
        type="file"
        multiple
        hidden
        aria-label="Choose a picture or sketch"
        onChange={(event) => {
          attachments.add(Array.from(event.currentTarget.files ?? []));
          event.currentTarget.value = "";
        }}
      />
      <IconButton
        type="button"
        variant="ghost"
        size="icon-compact"
        label="Add a picture or sketch"
        data-attach=""
        disabled={busy}
        onClick={() => chooser.current?.click()}
      >
        <Paperclip aria-hidden />
      </IconButton>
    </>
  );
}
