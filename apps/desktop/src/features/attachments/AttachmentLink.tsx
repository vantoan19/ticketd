import { RecordLink } from "@/components/ui/record-link";
import { useContext, useEffect, useState, type ReactNode } from "react";
import { attachments } from "@/lib/api/attachments";
import { fileType, type FileFamily } from "./file-words";
import { FileIcon } from "./AttachmentThumbnail";
import "./file-card.css";
import type { ReferenceReplacement } from "./AttachmentPreview";
import { AttachmentOpenInPane } from "./attachment-place";
import { PlacePreview } from "./AttachmentPlace";

/** The glyph of a link's file family, once the reference resolves. */
function useFamily(uri: string, wanted: boolean) {
  const [found, setFound] = useState<{ uri: string; family: FileFamily }>();
  useEffect(() => {
    if (!wanted) return;
    let current = true;
    attachments
      .resolve(uri)
      .then((file) => {
        if (current)
          setFound({ uri, family: fileType(file.original_filename).family });
      })
      .catch(() => {});
    return () => {
      current = false;
    };
  }, [uri, wanted]);
  return found?.uri === uri ? found.family : undefined;
}

/**
 * An authored inline label. Opening captures the exact selected reference. With
 * `glyph`, a 14px glyph of the file's family leads the words, so a link in a
 * sentence reads as a file.
 */
export function AttachmentLink({
  uri,
  children,
  onReplace,
  glyph = false,
}: {
  uri: string;
  children: ReactNode;
  onReplace?: ReferenceReplacement | undefined;
  glyph?: boolean;
}) {
  const family = useFamily(uri, glyph);
  const openInPane = useContext(AttachmentOpenInPane);
  const [preview, setPreview] = useState<{
    uri: string;
    replace: typeof onReplace;
  } | null>(null);
  return (
    <>
      <RecordLink
        onClick={(event) => {
          if (openInPane)
            openInPane(
              uri,
              typeof children === "string" ? children : undefined,
              event.currentTarget,
            );
          else setPreview({ uri, replace: onReplace });
        }}
      >
        {family && (
          <span className="attachment-link-glyph">
            <FileIcon family={family} />
          </span>
        )}
        {children}
      </RecordLink>
      {preview && (
        <PlacePreview
          uri={preview.uri}
          onClose={() => setPreview(null)}
          onReplace={preview.replace}
        />
      )}
    </>
  );
}
