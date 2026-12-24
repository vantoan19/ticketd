import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { IconButton } from "@/components/ui/icon-button";
import { useStill } from "@/features/attachments/attachment-still";
import { attachments, type Attachment } from "@/lib/api/attachments";
import type { BrowseTicket } from "@/lib/api/client";
import "./board-quick-look.css";

export type CoverImage = NonNullable<
  Extract<BrowseTicket, { cover_image?: unknown }>["cover_image"]
>;

/** The card's cover as the attachment record its still is read from. */
export function coverAttachment(image: CoverImage): Attachment {
  return {
    id: image.id,
    display_name: image.display_name,
    original_filename: image.original_filename,
    size_bytes: 1,
    kind: "local_snapshot",
    uploaded_copy: false,
    locator: image.locator,
    quarantined: false,
    purge_state: "retained",
    added_at: null,
  };
}

function Picture({ file, alt }: { file: Attachment; alt: string }) {
  const still = useStill(file, true, "picture");
  const picture = still?.kind === "image" ? still : null;
  return (
    <>
      {!picture?.loaded && <DesktopIcon name="Image" size={16} />}
      {picture && (
        <img
          key={picture.url}
          src={picture.url}
          hidden={!picture.loaded}
          alt={alt}
          draggable={false}
          onLoad={picture.onLoad}
          onError={picture.onError}
        />
      )}
    </>
  );
}

/** A ticket's pictures over the Board, opened on the card's cover. */
export function BoardQuickLook({
  ticket,
  cover,
  onClose,
  onOpenTicket,
}: {
  ticket: BrowseTicket;
  cover: CoverImage;
  onClose: () => void;
  onOpenTicket: (reference: string) => void;
}) {
  const [current, setCurrent] = useState(cover.id);
  const [actual, setActual] = useState(false);
  const [files, setFiles] = useState<Attachment[]>(() => [
    coverAttachment(cover),
  ]);
  const { reference } = ticket;
  useEffect(() => {
    let active = true;
    // Without the list the cover still shows; only its neighbours are missing.
    void attachments.forTicket(reference).then(
      (found) => {
        const pictures = found.filter((file) =>
          /\.(png|jpe?g|gif|webp|bmp)$/i.test(file.original_filename),
        );
        if (active && pictures.length) setFiles(pictures);
      },
      () => {},
    );
    return () => {
      active = false;
    };
  }, [reference]);
  const index = Math.max(
    0,
    files.findIndex((file) => file.id === current),
  );
  const file = files[index]!;
  const show = (next: number) => {
    setCurrent(files[(next + files.length) % files.length]!.id);
    setActual(false);
  };
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent
        variant="flush"
        size="lg"
        className="board-look"
        onKeyDown={(event) => {
          if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
          event.preventDefault();
          event.stopPropagation();
          show(index + (event.key === "ArrowRight" ? 1 : -1));
        }}
      >
        <header className="board-look-header">
          <DialogTitle>{file.display_name}</DialogTitle>
          <DialogDescription>
            {reference} · {ticket.title}
          </DialogDescription>
        </header>
        <div className="board-look-image" data-size={actual ? "actual" : "fit"}>
          <button
            type="button"
            title={actual ? "Fit image" : "Enlarge image"}
            onClick={() => setActual(!actual)}
          >
            <Picture key={file.id} file={file} alt={file.display_name} />
          </button>
        </div>
        <footer className="board-look-footer">
          <div className="board-look-pager">
            <IconButton
              label="Previous file"
              size="icon-sm"
              onClick={() => show(index - 1)}
            >
              <DesktopIcon name="ChevronLeft" />
            </IconButton>
            <span aria-live="polite">
              {index + 1} of {files.length}
            </span>
            <IconButton
              label="Next file"
              size="icon-sm"
              onClick={() => show(index + 1)}
            >
              <DesktopIcon name="ChevronRight" />
            </IconButton>
          </div>
          <div className="board-look-film">
            {files.map((item, position) => (
              <button
                key={item.id}
                type="button"
                title={item.display_name}
                aria-label={item.display_name}
                aria-pressed={position === index}
                onClick={() => show(position)}
              >
                <Picture file={item} alt="" />
              </button>
            ))}
          </div>
          <Button
            variant="outline"
            size="sm"
            onClick={() => {
              onClose();
              requestAnimationFrame(() => onOpenTicket(reference));
            }}
          >
            Open ticket
            <DesktopIcon name="ArrowUpRight" />
          </Button>
        </footer>
      </DialogContent>
    </Dialog>
  );
}
