import { useEffect, useRef, useState, type ReactNode } from "react";
import { Pencil, X } from "@/lib/icons";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { isComment, useQuotes, type Quote } from "@/features/chats/quotes";
import { useChatClient } from "./client";
import { LineCommentForm } from "./LineComment";
import {
  markedPicture,
  readPictureComment,
  type PictureCommentAnchor,
} from "./picture-comment-anchors";
import { watchStepPictures } from "./step-picture-availability";

function PictureCutout({
  chatId,
  picture,
  missingActions,
}: {
  chatId: string;
  picture: PictureCommentAnchor;
  missingActions: ReactNode;
}) {
  const client = useChatClient();
  const [shown, setShown] = useState<{
    picture: PictureCommentAnchor;
    src?: string;
  }>();
  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let last: string | undefined;
    const refresh = async () => {
      try {
        const url = await readPictureComment(client, chatId, picture);
        if (!url) throw new Error("Picture unavailable");
        if (!active) return;
        const cutout = last ?? (await markedPicture(url, picture, 240)).dataUrl;
        if (!active) return;
        if (last !== cutout) setShown({ picture, src: cutout });
        last = cutout;
      } catch {
        if (!active) return;
        setShown({ picture });
        last = undefined;
      }
      if (picture.source.kind !== "step" && active)
        timer = setTimeout(refresh, 5000);
    };
    void refresh();
    const stepId =
      picture.source.kind === "step" ? picture.source.id : undefined;
    const stop = stepId
      ? watchStepPictures(client, chatId, (ids) => {
          if (!ids?.has(stepId)) {
            active = false;
            setShown({ picture });
          }
        })
      : undefined;
    return () => {
      active = false;
      clearTimeout(timer);
      stop?.();
    };
  }, [client, chatId, picture]);
  if (shown?.picture !== picture)
    return <span role="status">Checking picture…</span>;
  return shown.src ? (
    <img
      className="chat-picture-cutout"
      src={shown.src}
      alt={`Marked area for comment ${picture.number}`}
    />
  ) : (
    <div className="flex flex-col gap-1">
      <p role="status" className="chat-fine">
        This picture changed or is unavailable. Replace or remove it to send.
      </p>
      {missingActions}
    </div>
  );
}

/**
 * Quotes waiting in the composer: a muted source line, with Remove quote on
 * hover or focus, over two clamped lines beside a rule. No card: the composer
 * stays the only box. A long selection is kept whole and says how long it is.
 */
export function ComposerQuotes({
  quotes,
  chatId,
  onRemove,
  onEditComment,
  onRemovePicture,
}: {
  quotes: Quote[];
  chatId?: string;
  onRemove: (id: string) => void;
  onEditComment?: (id: string, text: string) => void;
  onRemovePicture?: (id: string) => void;
}) {
  const { replacement, replacePicture } = useQuotes(chatId ?? "");
  const [editing, setEditing] = useState<string | null>(null);
  const [removeFailure, setRemoveFailure] = useState(false);
  const editButton = useRef<HTMLButtonElement | null>(null);
  function finishEdit() {
    setEditing(null);
    editButton.current?.focus({ preventScroll: true });
  }
  if (quotes.length === 0) return null;
  return (
    <ul className="chat-quotes" aria-label="Quotes">
      {quotes.map((quote) => {
        const lines = quote.text.split("\n").length;
        return (
          <li
            key={quote.id}
            className="chat-quote"
            data-picture={quote.picture ? "" : undefined}
          >
            <div className="chat-quote-source">
              <span>{quote.source}</span>
              {isComment(quote) && onEditComment && (
                <IconButton
                  type="button"
                  label={`Edit comment for ${quote.source}`}
                  onClick={(event) => {
                    editButton.current = event.currentTarget;
                    setEditing(quote.id);
                  }}
                >
                  <Pencil aria-hidden />
                </IconButton>
              )}
              <span className="chat-quote-remove">
                <IconButton
                  type="button"
                  label={
                    isComment(quote)
                      ? `Remove comment for ${quote.source}`
                      : "Remove quote"
                  }
                  onClick={() => {
                    try {
                      onRemove(quote.id);
                      setRemoveFailure(false);
                    } catch {
                      setRemoveFailure(true);
                    }
                  }}
                >
                  <X aria-hidden />
                </IconButton>
              </span>
            </div>
            {quote.code && (
              <code className="block rounded-sm bg-accent px-2 font-mono wrap-anywhere whitespace-pre-wrap">
                {quote.code.lineText}
              </code>
            )}
            {quote.selection?.excerpt && (
              <p className="chat-quote-text">{quote.selection.excerpt}</p>
            )}
            {quote.picture && chatId && (
              <PictureCutout
                chatId={chatId}
                picture={quote.picture}
                missingActions={
                  <>
                    <div className="flex flex-wrap gap-1">
                      <Button
                        type="button"
                        variant="ghost"
                        size="compact"
                        aria-pressed={replacement?.id === quote.id}
                        onClick={() =>
                          replacePicture(
                            replacement?.id === quote.id ? undefined : quote.id,
                          )
                        }
                      >
                        Replace picture
                      </Button>
                      <Button
                        type="button"
                        variant="ghost"
                        size="compact"
                        onClick={() => {
                          try {
                            onRemovePicture?.(quote.id);
                            setRemoveFailure(false);
                          } catch {
                            setRemoveFailure(true);
                          }
                        }}
                      >
                        Remove picture
                      </Button>
                    </div>
                    {replacement?.id === quote.id && (
                      <p role="status" className="chat-fine">
                        Open a picture in this Chat and choose Replace picture
                        for comment {quote.picture.number}.
                      </p>
                    )}
                  </>
                }
              />
            )}
            {editing === quote.id && onEditComment ? (
              <LineCommentForm
                label={`Edit comment for ${quote.source}`}
                initialText={quote.text}
                onCancel={finishEdit}
                onSave={(body) => {
                  onEditComment(quote.id, body);
                  finishEdit();
                }}
              />
            ) : (
              <>
                <p className="chat-quote-text">{quote.text}</p>
                {lines > 2 && (
                  <span className="chat-quote-lines">{lines} lines</span>
                )}
              </>
            )}
          </li>
        );
      })}
      {removeFailure && (
        <li role="alert">
          Couldn’t remove the comment. It is still in your message box.
        </li>
      )}
    </ul>
  );
}
