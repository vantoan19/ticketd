import { useLayoutEffect, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { AttachmentThumbnail } from "@/features/attachments/AttachmentThumbnail";
import { useNearStill } from "@/features/attachments/attachment-still";
import { useNearViewport } from "@/features/attachments/use-near-viewport";
import type { ArtifactMemberRef } from "@/lib/api/artifact-viewers";
import type { ArtifactType, ArtifactLibraryEntry } from "@/lib/api/artifacts";
import type { Attachment } from "@/lib/api/attachments";
import { skip, useRead } from "@/lib/workspace-reads";
import { artifactPresentationRead } from "./artifact-viewer-reads";
import { fileIcon, typeIcons } from "./artifact-words";
import { DesignPicture } from "./design-picture/DesignPicture";
import { SlideCanvas } from "./slides/SlideCanvas";
import { WAVE } from "./wave";
import "./slides/slides.css";

export type ThumbSource = ArtifactLibraryEntry["thumbnail"];

const PICTURE = /\.(png|jpe?g|gif|webp|bmp|svg|pdf|mp4|m4v|mov|webm)$/i;

/** A film's first picture, or a picture saved beside it, under the play mark. */
function VideoCover({ file }: { file: Attachment | null }) {
  const { ref, still } = useNearStill(file ?? undefined, "cover");
  return (
    <span className="artifact-cover is-video" ref={ref}>
      {still?.kind === "image" ? (
        <img
          key={still.url}
          src={still.url}
          alt=""
          hidden={!still.loaded}
          onLoad={still.onLoad}
          onError={still.onError}
        />
      ) : still?.kind === "video" ? (
        <video
          key={still.url}
          src={still.url}
          preload="metadata"
          muted
          playsInline
          tabIndex={-1}
          hidden={!still.loaded}
          onLoadedMetadata={still.onLoad}
          onError={still.onError}
        />
      ) : null}
      <DesktopIcon name="CirclePlay" size={18} />
    </span>
  );
}

/** A deck's first slide; the drawn cover until it is read, and when it cannot be. */
function DeckCover({ deck: member }: { deck: ArtifactMemberRef | undefined }) {
  const [ref, near] = useNearViewport<HTMLSpanElement>();
  const content = useRead(
    artifactPresentationRead,
    near && member ? member : skip,
  ).value;
  const deck = content?.kind === "deck" ? content.deck : null;
  const slide = deck?.slides[0];
  const [box, setBox] = useState({ width: 0, height: 0 });
  useLayoutEffect(() => {
    const element = ref.current;
    if (!slide || !element) return;
    const measure = () =>
      setBox({ width: element.clientWidth, height: element.clientHeight });
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [ref, slide]);
  return (
    <span
      className="artifact-cover is-slide"
      data-drawn={slide ? undefined : ""}
      ref={ref}
    >
      {deck && slide ? (
        box.width > 0 && (
          <SlideCanvas
            deck={deck}
            slide={slide}
            scale={Math.max(box.width / deck.width, box.height / deck.height)}
            label=""
          />
        )
      ) : (
        <>
          <i />
          <i />
        </>
      )}
    </span>
  );
}

/**
 * The picture of an Artifact: a Design's first screen, its own picture, first page,
 * first slide or a film's first picture. A kind without one
 * gets a drawn cover that shows no content, or its kind's mark.
 */
export function ArtifactThumb({
  type,
  thumbnail,
  primary,
  version,
}: {
  type: ArtifactType;
  thumbnail: ThumbSource;
  /** The name of the primary File, for the mark of a plain file without a picture. */
  primary: string | undefined;
  /** The version shown, whose first slide or screen makes its picture. */
  version?: ArtifactMemberRef | undefined;
}) {
  const filename = thumbnail?.locator.split("/").pop();
  const file: Attachment | null =
    thumbnail && filename && PICTURE.test(filename)
      ? {
          id: thumbnail.target ?? thumbnail.attachment_id,
          display_name: filename,
          original_filename: filename,
          size_bytes: 0,
          kind: "local_snapshot",
          locator: thumbnail.locator,
        }
      : null;
  const picture =
    type === "video" ? (
      <VideoCover file={file} />
    ) : file ? (
      <AttachmentThumbnail file={file} size="navigator" />
    ) : type === "audio" ? (
      <span className="artifact-cover is-wave">
        {WAVE.map((height, bar) => (
          <i key={bar} style={{ height }} />
        ))}
      </span>
    ) : type === "spreadsheet" ? (
      <span className="artifact-cover is-sheet" />
    ) : type === "presentation" ? (
      <DeckCover deck={version} />
    ) : (
      <DesktopIcon
        name={type === "file" && primary ? fileIcon(primary) : typeIcons[type]}
        size={20}
      />
    );
  return (
    <span
      className="artifact-thumb"
      data-page={/\.pdf$/i.test(primary ?? filename ?? "") || undefined}
      aria-hidden="true"
    >
      {type === "design" && version ? (
        <DesignPicture
          artifactId={version.artifactId}
          versionId={version.versionId}
          fallback={picture}
        />
      ) : (
        picture
      )}
    </span>
  );
}
