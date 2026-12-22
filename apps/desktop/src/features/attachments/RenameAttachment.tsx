import { useLayoutEffect, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { FailureCaption } from "@/components/ui/failure-alert";
import { FieldError } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { useFieldAssociation } from "@/components/ui/use-field-association";
import { attachments, type Attachment } from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";

/**
 * Renames a file in place, in the preview header: the title becomes the
 * field, with Save and Cancel beside it (never a dialog over the preview).
 * Only the name ticketd shows changes; links keep their text. Enter saves,
 * Escape cancels. A save that failed keeps the draft and its request
 * identity, so Retry repeats the same request.
 */
export function RenameAttachment({
  file,
  onClose,
  onRenamed,
}: {
  file: Attachment;
  onClose: () => void;
  onRenamed: (file: Attachment) => void;
}) {
  const [name, setName] = useState(file.display_name);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<FailureDescription | null>(null);
  const request = useRef<{ name: string; id: string } | null>(null);
  const mounted = useRef(false);
  useLayoutEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const blocked = name.trim() ? null : "Enter a name.";
  const nameField = useFieldAssociation({ invalid: blocked !== null });
  async function save() {
    if (blocked || busy) return;
    if (name === file.display_name) {
      onClose();
      return;
    }
    setBusy(true);
    setError(null);
    if (request.current?.name !== name)
      request.current = { name, id: crypto.randomUUID() };
    try {
      const renamed = await attachments.rename(
        file.id,
        name,
        request.current.id,
      );
      onRenamed(renamed);
      if (mounted.current) onClose();
    } catch (reason) {
      setError(describeFailure(reason, "rename the file"));
    } finally {
      setBusy(false);
    }
  }
  return (
    <form
      className="attachment-rename"
      onKeyDown={(event) => {
        if (
          event.key !== "Escape" ||
          event.defaultPrevented ||
          event.nativeEvent.isComposing ||
          event.keyCode === 229
        )
          return;
        if (
          event.target instanceof Element &&
          event.target.closest('[data-slot="popover-content"]')
        )
          return;
        event.preventDefault();
        event.stopPropagation();
        if (!busy) onClose();
      }}
      onSubmit={(event) => {
        event.preventDefault();
        void save();
      }}
    >
      <Input
        {...nameField.control}
        aria-label="Display name"
        className="h-8"
        autoFocus
        value={name}
        disabled={busy}
        onFocus={(event) => event.currentTarget.select()}
        onChange={(event) => setName(event.target.value)}
      />
      <Button type="submit" size="sm" disabled={busy || blocked !== null}>
        {busy ? "Saving…" : "Save name"}
      </Button>
      <Button
        type="button"
        variant="ghost"
        size="sm"
        disabled={busy}
        onClick={onClose}
      >
        Cancel
      </Button>
      {blocked ? (
        <div className="attachment-rename-failure">
          <FieldError {...nameField.error}>{blocked}</FieldError>
        </div>
      ) : (
        error && (
          <div className="attachment-rename-failure">
            <FailureCaption
              label="Not renamed"
              failure={error}
              onRetry={() => void save()}
            />
          </div>
        )
      )}
    </form>
  );
}
