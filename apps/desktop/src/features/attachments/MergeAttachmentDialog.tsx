import { useEffect, useId, useRef, useState } from "react";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { RadioGroup } from "radix-ui";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { SearchInput } from "@/components/ui/search-input";
import { compactAgo } from "@/lib/format";
import { describeFailure } from "@/lib/api/describe-failure";
import {
  attachments,
  type Attachment,
  type AttachmentMerge,
  type AttachmentSearchResult,
} from "@/lib/api/attachments";
import { AttachmentThumbnail } from "./AttachmentThumbnail";
import { fileType } from "./file-words";
import { formatSize } from "./format-size";

type MergeTarget = Pick<AttachmentSearchResult, "attachment" | "owner_label">;

export function MergeAttachmentDialog({
  source,
  onClose,
  onMerged,
}: {
  source: Attachment;
  onClose: () => void;
  onMerged: (result: AttachmentMerge, target: Attachment) => void;
}) {
  const [query, setQuery] = useState("");
  const [attempt, setAttempt] = useState(0);
  const [selected, setSelected] = useState<Attachment>();
  const [busy, setBusy] = useState(false);
  const submitting = useRef(false);
  const requestId = useRef<string | undefined>(undefined);
  const [submissionError, setSubmissionError] =
    useState<ReturnType<typeof describeFailure>>();
  const [result, setResult] = useState<{
    attempt: number;
    query: string;
    candidates?: MergeTarget[];
    error?: ReturnType<typeof describeFailure>;
  }>();
  const search = useRef<HTMLInputElement>(null);
  const inputId = useId();
  const matching =
    result?.query === query && result.attempt === attempt ? result : undefined;

  useEffect(() => {
    let current = true;
    async function findTargets() {
      const candidates: MergeTarget[] = [];
      const limit = 40;
      try {
        for (let offset = 0; current; offset += limit) {
          const rows = await attachments.search({
            search: query,
            ticket: null,
            state: "all",
            limit,
            offset,
            includeOwner: true,
          });
          if (!current) return;
          for (const { attachment, missing, owner_label } of rows) {
            if (
              attachment.id !== source.id &&
              attachment.kind === "local_snapshot" &&
              !attachment.uploaded_copy &&
              !attachment.quarantined &&
              (attachment.purge_state ?? "retained") === "retained" &&
              !missing
            ) {
              candidates.push({ attachment, owner_label });
            }
          }
          if (candidates.length >= limit || rows.length < limit) break;
        }
        if (current)
          setResult({ attempt, query, candidates: candidates.slice(0, limit) });
      } catch (error) {
        if (current)
          setResult({
            attempt,
            query,
            error: describeFailure(error, "find files"),
          });
      }
    }
    void findTargets();
    return () => {
      current = false;
    };
  }, [attempt, query, source.id]);

  async function submit() {
    if (!selected || submitting.current) return;
    submitting.current = true;
    requestId.current ??= crypto.randomUUID();
    setBusy(true);
    setSubmissionError(undefined);
    try {
      onMerged(
        await attachments.merge(source.id, selected.id, requestId.current),
        selected,
      );
    } catch (error) {
      setSubmissionError(describeFailure(error, "merge the files"));
    } finally {
      submitting.current = false;
      setBusy(false);
    }
  }

  return (
    <DialogShell
      open
      onOpenChange={(shown) => {
        if (!shown && !busy) onClose();
      }}
      title="Merge into another file"
      description={`${source.display_name} becomes an older version of the file you pick. Links to it keep working.`}
      primaryLabel="Merge"
      primaryIcon={<DesktopIcon name="GitMerge" />}
      submitShortcut
      blockedReason={busy ? "Merging…" : selected ? null : "Choose a file."}
      initialFocus={search}
      busy={busy}
      onSubmit={() => void submit()}
      error={
        submissionError && (
          <FailureAlert size="compact" failure={submissionError} />
        )
      }
    >
      <div className="merge-attachment-dialog flex flex-col gap-2">
        <label htmlFor={inputId} className="text-sm font-medium">
          Merge into
        </label>
        <SearchInput
          id={inputId}
          ref={search}
          size="default"
          clearable={false}
          placeholder="Search files…"
          value={query}
          onValueChange={(value) => {
            setQuery(value);
            setSelected(undefined);
            setSubmissionError(undefined);
            requestId.current = undefined;
          }}
          disabled={busy}
        />
        {!matching && (
          <p role="status" className="text-sm text-muted-foreground">
            Finding files…
          </p>
        )}
        {matching?.error && (
          <>
            <FailureAlert size="compact" failure={matching.error} />
            <div>
              <Button size="compact" onClick={() => setAttempt(attempt + 1)}>
                Retry
              </Button>
            </div>
          </>
        )}
        {matching?.candidates?.length === 0 && (
          <p className="text-sm text-muted-foreground">No matching files.</p>
        )}
        {Boolean(matching?.candidates?.length) && (
          <RadioGroup.Root
            className="q-scroll flex max-h-64 flex-col gap-0.5 overflow-y-auto rounded-lg border border-border p-1"
            aria-label="Matching files"
            orientation="vertical"
            value={selected?.id ?? ""}
            disabled={busy}
            onValueChange={(id) => {
              const target = matching?.candidates?.find(
                (entry) => entry.attachment.id === id,
              )?.attachment;
              if (!target) return;
              if (selected?.id !== target.id) requestId.current = undefined;
              setSelected(target);
              setSubmissionError(undefined);
            }}
          >
            {matching?.candidates?.map(
              ({ attachment: target, owner_label }) => (
                <Button
                  key={target.id}
                  asChild
                  variant={selected?.id === target.id ? "secondary" : "ghost"}
                  size="xs"
                  className="h-14 min-h-14 justify-start"
                >
                  <RadioGroup.Item value={target.id}>
                    <span
                      aria-hidden="true"
                      className="merge-attachment-dialog-radio grid size-4 shrink-0 place-items-center rounded-full border border-muted-foreground"
                    >
                      <RadioGroup.Indicator className="size-1.5 rounded-full bg-background" />
                    </span>
                    <AttachmentThumbnail file={target} />
                    <span className="flex min-w-0 flex-1 flex-col items-start font-normal">
                      <span className="truncate max-w-full">
                        {target.display_name}
                      </span>
                      <span className="max-w-full truncate text-xs text-muted-foreground">
                        {owner_label && <>{owner_label} · </>}
                        {fileType(target.original_filename).word} ·{" "}
                        {formatSize(target.size_bytes)}
                      </span>
                    </span>
                    {target.added_at && (
                      <time
                        dateTime={target.added_at}
                        className="shrink-0 self-end text-xs text-muted-foreground"
                      >
                        {compactAgo(target.added_at)}
                      </time>
                    )}
                  </RadioGroup.Item>
                </Button>
              ),
            )}
          </RadioGroup.Root>
        )}
      </div>
    </DialogShell>
  );
}
