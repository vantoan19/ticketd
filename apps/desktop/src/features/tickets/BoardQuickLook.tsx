import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { FailureAlert } from "@/components/ui/failure-alert";
import { IconButton } from "@/components/ui/icon-button";
import { Tooltip } from "@/components/ui/tooltip";
import { useStill } from "@/features/attachments/attachment-still";
import { attachments, type Attachment } from "@/lib/api/attachments";
import type { BrowseTicket } from "@/lib/api/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { coverAttachment, type CoverImage } from "./board-cover";
import "./board-quick-look.css";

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
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [attempt, setAttempt] = useState(0);
  const { reference } = ticket;
  useEffect(() => {
    let active = true;
    // Without the list the cover still shows; only its neighbours are missing.
    attachments.forTicket(reference).then(
      (found) => {
        const pictures = found.filter((file) =>
          /\.(png|jpe?g|gif|webp|bmp)$/i.test(file.original_filename),
        );
        if (!active) return;
        setFailure(null);
        if (pictures.length) setFiles(pictures);
      },
      (reason: unknown) => {
        if (active)
          setFailure(describeFailure(reason, "load the other pictures"));
      },
    );
    return () => {
      active = false;
    };
  }, [reference, attempt]);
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
        onOpenAutoFocus={(event) => {
          // The strip hides on a narrow screen; the pager takes its place.
          const dialog = event.currentTarget as HTMLElement;
          const pressed = dialog.querySelector<HTMLElement>(
            '.board-look-film [aria-pressed="true"]',
          );
          const target = pressed?.offsetWidth
            ? pressed
            : dialog.querySelector<HTMLElement>("footer button");
          if (!target) return;
          event.preventDefault();
          target.focus();
        }}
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
          <Tooltip content={actual ? "Fit image" : "Enlarge image"}>
            <button type="button" onClick={() => setActual(!actual)}>
              <Picture key={file.id} file={file} alt={file.display_name} />
            </button>
          </Tooltip>
        </div>
        {failure && (
          <FailureAlert
            size="compact"
            failure={failure}
            onRetry={() => setAttempt(attempt + 1)}
          />
        )}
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
              <Tooltip key={item.id} content={item.display_name}>
                <button
                  type="button"
                  aria-label={item.display_name}
                  aria-pressed={position === index}
                  onClick={() => show(position)}
                >
                  <Picture file={item} alt="" />
                </button>
              </Tooltip>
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
