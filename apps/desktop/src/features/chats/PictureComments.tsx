import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { useStatusLine } from "@/components/ui/use-status-line";
import { IconButton } from "@/components/ui/icon-button";
import { MessageSquarePlus } from "@/lib/icons";
import { RegionLayer } from "@/features/discussions/RegionLayer";
import type { Region } from "@/features/discussions/region";
import { LineCommentForm } from "./LineComment";
import { useLineCommentRecipient } from "./line-comment-rows";
import {
  pictureDigest,
  samePictureSource,
  type PictureCommentAnchor,
  type PictureCommentSource,
} from "./picture-comment-anchors";
import { useQuotes } from "./quotes";

export type PictureReview = {
  chatId: string;
  title: string;
  source: PictureCommentSource;
  onBegin?: () => void;
  onShowDraft?: (() => void) | undefined;
};

const initialRegion: Region = {
  kind: "image_region",
  x: 5000,
  y: 5000,
  width: 0,
  height: 0,
};

export function usePictureComments(
  review?: PictureReview,
  url?: string,
  compact = false,
) {
  const status = useStatusLine();
  const dismissAdded = useRef<(() => void) | void>(undefined);
  useEffect(() => () => dismissAdded.current?.(), []);
  const recipient = useLineCommentRecipient(review?.chatId);
  const { quotes, addPictureComment, replacement, replacePicture } = useQuotes(
    review?.chatId ?? "",
    Boolean(review),
  );
  const [verified, setVerified] = useState<{ url: string; digest: string }>();
  const [picking, setPicking] = useState(false);
  const [selection, setSelection] = useState<{
    anchor: Omit<PictureCommentAnchor, "number">;
    replacement: typeof replacement;
  }>();
  // A different or edited draft must never inherit the previous editor's spot.
  if (selection && selection.replacement !== replacement)
    setSelection(undefined);
  const selected = selection?.anchor;
  const [active, setActive] = useState<string | null>(null);
  const button = useRef<HTMLButtonElement>(null);
  const restoreFocus = useRef(false);
  useLayoutEffect(() => {
    if (restoreFocus.current && !picking && !selected) {
      restoreFocus.current = false;
      button.current?.focus({ preventScroll: true });
    }
  }, [picking, selected]);
  useEffect(() => {
    if (!url || !review?.chatId) return;
    let current = true;
    void pictureDigest(url).then(
      (digest) => {
        if (current) setVerified({ url, digest });
      },
      () => {},
    );
    return () => {
      current = false;
    };
  }, [url, review?.chatId]);
  const digest = verified?.url === url ? verified?.digest : undefined;
  if (!review) return {};

  function cancel() {
    restoreFocus.current = true;
    setPicking(false);
    setSelection(undefined);
    replacePicture();
  }

  const pins = quotes.flatMap(({ id, picture }) =>
    picture &&
    picture.digest === digest &&
    samePictureSource(review.source, picture.source)
      ? [{ id, number: picture.number, region: picture.region }]
      : [],
  );
  const activeComment =
    active && pins.some((pin) => pin.id === active)
      ? quotes.find((quote) => quote.id === active)
      : undefined;
  const pick = (region: Region) => {
    if (!digest) return;
    setSelection({
      replacement,
      anchor: {
        source: review.source,
        title: review.title,
        digest,
        recipient: replacement?.picture
          ? replacement.picture.recipient
          : recipient(),
        region,
      },
    });
    setPicking(false);
  };
  const label = replacement?.picture
    ? `Replace picture for comment ${replacement.picture.number}`
    : "Comment on a spot";
  const controlProps = {
    ref: button,
    type: "button" as const,
    disabled: !digest,
    "aria-pressed": picking || Boolean(selected),
    onClick: () => {
      if (picking || selected) cancel();
      else {
        dismissAdded.current?.();
        review.onBegin?.();
        setActive(null);
        setPicking(true);
      }
    },
  };
  return {
    editing: Boolean(selected),
    control: url ? (
      compact ? (
        <IconButton
          {...controlProps}
          label={label}
          size="icon-compact"
          variant="ghost"
        >
          <MessageSquarePlus aria-hidden />
        </IconButton>
      ) : (
        <Button {...controlProps} variant="ghost" size="compact">
          {label}
        </Button>
      )
    ) : undefined,
    overlay: (picking || selected || pins.length > 0) && (
      <RegionLayer
        pins={pins}
        active={active}
        onPin={(id) => setActive((now) => (now === id ? null : id))}
        picking={picking}
        draft={
          picking
            ? initialRegion
            : selected?.digest === digest
              ? (selected?.region ?? null)
              : null
        }
        onPick={pick}
        onCancel={cancel}
      />
    ),
    editor: selected ? (
      <div className="min-w-0 px-3 pt-2">
        {selected.digest !== digest && (
          <p role="status">
            The picture changed. Your words can still be added to the draft.
          </p>
        )}
        <LineCommentForm
          label={label}
          initialText={replacement?.text ?? ""}
          onCancel={cancel}
          onSave={(text) => {
            addPictureComment(selected, text, selection.replacement?.id);
            cancel();
            dismissAdded.current = status.show({
              message: "Added to your message",
              ...(review.onShowDraft && {
                action: { label: "Show", run: review.onShowDraft },
              }),
            });
          }}
        />
      </div>
    ) : activeComment ? (
      <p role="status" className="chat-fine px-3 py-2 wrap-anywhere">
        {activeComment.picture?.number}. {activeComment.text}
      </p>
    ) : undefined,
  };
}
