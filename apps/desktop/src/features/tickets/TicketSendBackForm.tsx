import type { ReactNode, Ref } from "react";
import { Button, ButtonKeyHint } from "@/components/ui/button";
import { Textarea } from "@/components/ui/textarea";
import {
  ariaKeyShortcuts,
  matchesShortcut,
  shortcutLabel,
} from "@/lib/shortcuts";

export function TicketSendBackForm({
  field,
  brief,
  label = "Ask for a change",
  changed = false,
  instead = false,
  sourceName,
  destination,
  retryDestination,
  meta,
  pending,
  disabled,
  onChange,
  onCancel,
  onSubmit,
}: {
  field: Ref<HTMLTextAreaElement>;
  brief: string;
  label?: string;
  changed?: boolean;
  instead?: boolean;
  sourceName: string | undefined;
  destination: string | undefined;
  retryDestination?: (() => void) | undefined;
  meta?: ReactNode;
  pending: boolean;
  disabled: boolean;
  onChange: (brief: string) => void;
  onCancel: () => void;
  onSubmit: () => void;
}) {
  return (
    <form
      className="ticket-review-form"
      aria-label="Send work back"
      onSubmit={(event) => {
        event.preventDefault();
        onSubmit();
      }}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        if (matchesShortcut(event, "ticket-review-send-back-submit")) {
          event.preventDefault();
          event.stopPropagation();
          onSubmit();
        } else if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          if (!pending) onCancel();
        }
      }}
    >
      <Textarea
        ref={field}
        rows={3}
        aria-label="What needs to change?"
        placeholder="What needs to change?"
        value={brief}
        readOnly={pending}
        onChange={(event) => onChange(event.target.value)}
      />
      {changed && (
        <p className="ticket-decision-byline" role="status">
          The outcome changed. Review where it leads before sending.
        </p>
      )}
      <div className="ticket-decision-row ticket-review-form-actions">
        <div className="ticket-review-form-leading">
          {meta && <div className="ticket-review-meta">{meta}</div>}
          {destination ? (
            <span className="ticket-decision-byline">
              {instead
                ? `The saved step was removed. Moves to ${destination} instead.`
                : `Moves the ticket to ${destination}`}
            </span>
          ) : retryDestination ? (
            <Button
              type="button"
              variant="ghost"
              size="compact"
              onClick={retryDestination}
            >
              Retry loading the return status
            </Button>
          ) : (
            <span className="ticket-decision-byline" role="status">
              Loading the return status…
            </span>
          )}
          {sourceName && (
            <span className="ticket-decision-byline">
              Not posted to {sourceName}
            </span>
          )}
        </div>
        <div className="ticket-review-form-buttons">
          <Button
            type="button"
            variant="ghost"
            size="compact"
            disabled={pending}
            onClick={onCancel}
            aria-keyshortcuts="Escape"
          >
            Cancel <ButtonKeyHint>Esc</ButtonKeyHint>
          </Button>
          <Button
            type="submit"
            size="compact"
            disabled={disabled || !destination || !brief.trim()}
            busy={pending}
            aria-keyshortcuts={ariaKeyShortcuts(
              "ticket-review-send-back-submit",
            )}
          >
            {destination ? `${label} · ${destination}` : label}
            <ButtonKeyHint>
              {shortcutLabel("ticket-review-send-back-submit")}
            </ButtonKeyHint>
          </Button>
        </div>
      </div>
    </form>
  );
}
