import { failureText } from "@/lib/api/describe-failure";
import { useEffect, useId, useState } from "react";
import {
  Brain,
  Check,
  ChevronDown,
  ChevronRight,
  ChevronUp,
  Circle,
  CircleCheck,
  Copy,
  File,
  FileDiff,
  FilePlus2,
  ListTodo,
} from "@/lib/icons";
import "@/features/chats/turn-reports.css";
import { Button } from "@/components/ui/button";
import { Spinner } from "@/components/ui/spinner";
import { Card, CardFooter } from "@/components/ui/card";
import { ContextMenuTarget } from "@/components/ui/context-menu-target";
import { IconButton } from "@/components/ui/icon-button";
import { ChangedFileRows } from "./chat-menus";
import { useChatMenuActions } from "./chat-menu-actions";
import {
  CompactPopover,
  CompactPopoverContent,
  CompactPopoverGroup,
  CompactPopoverRow,
  CompactPopoverTrigger,
} from "@/components/ui/compact-popover";
import { Tooltip } from "@/components/ui/tooltip";
import { useCopy } from "@/components/ui/use-copy";
import { TranscriptMarkdown } from "./ChatMarkdown";
import {
  fileTabTitle,
  turnChangesScope,
  turnChangesTarget,
  type OpenChatFile,
} from "./chat-file-tabs";
import type { ChangedFile, PlanStep, ItemOf } from "@/features/chats/client";
import { duration } from "@/features/chats/model";
import { useTranscriptDetail } from "@/features/chats/transcript-detail";
import { useReading } from "@/features/chats/use-transcript-scroll";
import { PathText } from "@/features/chats/FileName";
import {
  currentStep,
  fileCounts,
  fileKind,
  fileLabel,
  filesSummary,
  planCount,
  reasoningShown,
  reasoningWords,
} from "@/features/chats/reports";

/**
 * The views of what a harness reported beyond text and tools (#367): a turn's
 * reasoning, its plan and changed files, and the session's context window.
 * Each draws only what was reported; nothing is drawn for what was not.
 */

/** Its chevron shows on hover, focus or while open, as on every row. */
function Chevron({ open }: { open: boolean }) {
  return open ? (
    <ChevronDown size={14} aria-hidden className="chat-chevron" />
  ) : (
    <ChevronRight size={14} aria-hidden className="chat-chevron" />
  );
}

/** Seconds since `since`, ticking while shown; the clock is not read out. */
function useNow(running: boolean) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!running) return;
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, [running]);
  return now;
}

export function ReasoningRow({ item }: { item: ItemOf<"reasoning"> }) {
  const detail = useTranscriptDetail();
  const reading = useReading();
  const [toggled, setToggled] = useState<boolean>();
  const open = toggled ?? detail === "verbose";
  const id = useId();
  const running = item.state === "running";
  const now = useNow(running);
  if (!reasoningShown(item)) return null;
  const words = reasoningWords(item);
  const since =
    running && item.started_at != null && now - item.started_at >= 1000
      ? duration(now - item.started_at)
      : null;
  const line = (
    <>
      <span className="chat-row-icon" aria-hidden="true">
        {running ? <Spinner size={12} /> : <Brain size={16} />}
      </span>
      <span className="chat-step-words">
        {words.text}
        {since && <span aria-hidden="true"> · {since}</span>}
        {words.outcome && (
          <>
            <span aria-hidden> · </span>
            <span data-outcome="">{words.outcome}</span>
          </>
        )}
      </span>
    </>
  );
  if (!item.text)
    return <div className="chat-steps chat-report-row">{line}</div>;
  return (
    <>
      {/* A plain row, not a Button: the design draws the whole step line as the target. */}
      <button
        type="button"
        className="chat-steps chat-report-row"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        aria-label={words.label}
        onClick={(event) => {
          reading.keep(event.currentTarget, open ? undefined : id);
          setToggled(!open);
        }}
      >
        {line}
        <Chevron open={open} />
      </button>
      {open && (
        <div className="chat-reasoning" id={id}>
          <TranscriptMarkdown source={item.text} />
        </div>
      )}
    </>
  );
}

function StepGlyph({
  step,
  open,
}: {
  step: PlanStep;
  open: "Not finished" | "Not confirmed" | "In progress";
}) {
  return step.status === "completed" ? (
    <CircleCheck size={14} role="img" aria-label="Done" />
  ) : (
    <Circle size={14} role="img" aria-label={open} />
  );
}

export function PlanSteps({
  steps,
  open,
}: {
  steps: PlanStep[];
  /** What a step that is not done reads as. */
  open?: "Not finished" | "Not confirmed";
}) {
  const [unfolded, setUnfolded] = useState(false);
  // In a plan that ended open, three or more done steps fold into one line.
  const done = steps.filter((step) => step.status === "completed").length;
  const folds = open !== undefined && done >= 3;
  return (
    <ul className="chat-plan-steps">
      {folds && (
        <li data-fold="" data-done="">
          <CircleCheck size={14} aria-hidden />
          {/* A plain button, so the words are the target and keep the row's type. */}
          <button
            type="button"
            aria-expanded={unfolded}
            onClick={() => setUnfolded(!unfolded)}
          >
            {`${done} steps done`}
            <ChevronRight size={12} className="chat-chevron" aria-hidden />
          </button>
        </li>
      )}
      {steps.map((step, index) =>
        folds && !unfolded && step.status === "completed" ? null : (
          <li
            key={index}
            data-done={step.status === "completed" ? "" : undefined}
            data-now={step.status === "in_progress" && !open ? "" : undefined}
          >
            <StepGlyph
              step={step}
              open={
                open ??
                (step.status === "in_progress" ? "In progress" : "Not finished")
              }
            />
            <span>{step.text}</span>
          </li>
        ),
      )}
    </ul>
  );
}

/**
 * A turn's plan once the turn has ended. A finished plan is one row in the
 * turn; one left unfinished is a card, and can be saved as a Document.
 */
export function PlanCard({
  item,
  readOnly,
  onSave,
}: {
  item: ItemOf<"plan">;
  readOnly: boolean;
  onSave: (plan: ItemOf<"plan">) => void;
}) {
  const count = planCount(item.steps);
  if (item.state === "running" || count.total === 0) return null;
  if (item.state === "ended" && count.done === count.total)
    return (
      <div className="chat-steps chat-report-row">
        <span className="chat-row-icon" aria-hidden="true">
          <ListTodo size={16} />
        </span>
        <span className="chat-step-words">Plan · {count.text}</span>
      </div>
    );
  const open = item.state === "unconfirmed" ? "Not confirmed" : "Not finished";
  return (
    <Card asChild>
      <section className="chat-plan" aria-label={`Plan, ${count.text}`}>
        <div className="chat-plan-body">
          <div className="chat-plan-head">
            <span className="chat-plan-title">
              Plan · {count.text}
              <span className="chat-plan-state">{` · ${open}`}</span>
            </span>
          </div>
          {item.explanation && (
            <p className="chat-plan-note">{item.explanation}</p>
          )}
          <PlanSteps steps={item.steps} open={open} />
        </div>
        {!readOnly && (
          <CardFooter
            trailing={
              <Button
                variant="outline"
                size="compact"
                onClick={() => onSave(item)}
              >
                <FilePlus2 aria-hidden="true" />
                Save as Document
              </Button>
            }
          />
        )}
      </section>
    </Card>
  );
}

/**
 * The plan's only home while its turn runs: one line in the activity dock,
 * opening the steps. It never takes focus from the message box.
 */
export function PlanPill({ item }: { item: ItemOf<"plan"> }) {
  const [open, setOpen] = useState(false);
  const count = planCount(item.steps);
  const now = currentStep(item.steps);
  return (
    <CompactPopover open={open} onOpenChange={setOpen}>
      <CompactPopoverTrigger asChild>
        {/* An intrinsic-width summary in the dock (DESIGN: plan pill). */}
        <button
          type="button"
          className="chat-plan-pill"
          aria-expanded={open}
          onMouseDown={(event) => event.preventDefault()}
        >
          <span className="chat-plan-pill-icon" aria-hidden="true">
            <ListTodo className="chat-plan-pill-mark" />
            <ChevronUp size={14} aria-hidden className="chat-chevron" />
          </span>
          <span className="chat-plan-pill-count" aria-live="polite">
            Plan {count.text}
          </span>
          {now && (
            <>
              <span className="chat-plan-pill-separator" aria-hidden="true">
                ·
              </span>
              <span className="chat-plan-pill-now">{now}</span>
            </>
          )}
        </button>
      </CompactPopoverTrigger>
      <CompactPopoverContent
        aria-label={`Plan, ${count.text}`}
        onOpenAutoFocus={(event) => {
          // Pointer toggles leave a composer draft's focus alone.
          if (document.activeElement?.matches("textarea"))
            event.preventDefault();
        }}
      >
        {item.explanation && (
          <p className="chat-plan-note">{item.explanation}</p>
        )}
        <CompactPopoverGroup>
          {item.steps.map((step, index) => (
            <CompactPopoverRow
              key={index}
              icon={
                <StepGlyph
                  step={step}
                  open={
                    step.status === "in_progress"
                      ? "In progress"
                      : "Not finished"
                  }
                />
              }
              title={step.text}
            />
          ))}
        </CompactPopoverGroup>
      </CompactPopoverContent>
    </CompactPopover>
  );
}

export function FileRow({
  file,
  reportId,
  scope,
  onOpen,
  onPreview,
  summary = false,
}: {
  file: ChangedFile;
  reportId: string;
  scope?: string;
  onOpen: (path: string) => Promise<void>;
  onPreview?: OpenChatFile | undefined;
  summary?: boolean;
}) {
  const [failure, setFailure] = useState("");
  const { copied, copy } = useCopy();
  const menu = useChatMenuActions();
  const kind = file.confirmed ? fileKind(file) : null;
  const target =
    scope === undefined
      ? {
          kind: "diff" as const,
          path: file.open_path,
          title: fileTabTitle(file.path),
          toolId: reportId,
        }
      : turnChangesTarget(reportId, scope, file.open_path);
  const words = (
    <>
      {summary ? (
        <FileDiff size={16} aria-hidden />
      ) : (
        <File size={16} aria-hidden />
      )}
      <span className="chat-file-path">
        {summary ? fileTabTitle(file.path) : <PathText path={file.path} />}
      </span>
      {kind && !summary && (
        <span
          className="chat-file-kind"
          {...(file.from && { title: `Renamed from ${file.from}` })}
        >
          {kind}
        </span>
      )}
      {!file.confirmed && (
        <span className="chat-file-kind" data-outcome="">
          Not confirmed
        </span>
      )}
      <span className="chat-file-counts">{fileCounts(file)}</span>
    </>
  );
  return (
    <li>
      <ContextMenuTarget
        label={`${file.path} actions`}
        menu={() => (
          <ChangedFileRows
            relativePath={file.path}
            openPath={file.open_path}
            actions={menu}
            onOpenInTab={onPreview ? () => onPreview(target) : undefined}
          />
        )}
      >
        <div className="chat-file">
          {file.kind === "deleted" && !onPreview ? (
            <Tooltip content={file.path}>
              <div className="chat-file-main">{words}</div>
            </Tooltip>
          ) : (
            // A plain row, not a Button: the whole file row is the target.
            <Tooltip content={file.path}>
              <button
                type="button"
                className="chat-file-main"
                aria-label={fileLabel(file, !!onPreview)}
                onClick={(event) => {
                  if (onPreview) {
                    onPreview(target, event.currentTarget);
                    return;
                  }
                  void onOpen(file.open_path).then(
                    () => setFailure(""),
                    (reason: unknown) =>
                      setFailure(failureText(reason, `open ${file.path}`)),
                  );
                }}
              >
                {words}
              </button>
            </Tooltip>
          )}
          <span className="chat-file-copy">
            <IconButton
              label={copied ? "Copied" : "Copy path"}
              onClick={() => void copy("Path", file.path)}
            >
              {copied ? <Check aria-hidden /> : <Copy aria-hidden />}
            </IconButton>
          </span>
        </div>
      </ContextMenuTarget>
      {failure && <p className="chat-file-error">{failure}</p>}
    </li>
  );
}

const FIRST_FILES = 10;

/** The files a finished turn changed, below its response. */
export function FilesSummary({
  item,
  commandEdits,
  onOpen,
  onPreview,
}: {
  item: ItemOf<"files">;
  /** The turn also ran commands that edited files this list cannot name. */
  commandEdits: boolean;
  onOpen: (path: string) => Promise<void>;
  onPreview?: OpenChatFile | undefined;
}) {
  const [open, setOpen] = useState(false);
  const [all, setAll] = useState(false);
  const id = useId();
  const reading = useReading();
  if (item.state === "running" || item.files.length === 0) return null;
  const scope = turnChangesScope(item.turn_id, item.owner, item.id);
  const summary = filesSummary(item.files);
  const shown = all ? item.files : item.files.slice(0, FIRST_FILES);
  const more = item.files.length - shown.length;
  return (
    <div className="chat-files">
      <button
        type="button"
        className="chat-steps chat-report-row chat-files-summary"
        aria-expanded={onPreview ? undefined : open}
        aria-describedby={onPreview ? id : undefined}
        aria-controls={!onPreview && open ? id : undefined}
        onClick={(event) => {
          if (onPreview) {
            onPreview(turnChangesTarget(item.id, scope), event.currentTarget);
            return;
          }
          reading.keep(event.currentTarget, open ? undefined : id);
          setOpen(!open);
        }}
      >
        <span className="chat-row-icon" aria-hidden="true">
          <FileDiff size={14} />
        </span>
        <span className="chat-step-words">
          <span className="chat-files-summary-label">{summary.text}</span>
          {summary.unconfirmed && <> · {summary.unconfirmed}</>}
        </span>
        <Chevron open={open} />
        {onPreview && (
          <span
            id={id}
            className="chat-result-title text-muted-foreground"
            aria-hidden="true"
          >
            {item.files
              .slice(0, 3)
              .map((file) => fileTabTitle(file.path))
              .join(", ")}
            {item.files.length > 3 && "…"}
          </span>
        )}
        {summary.counts && (
          <>
            {" "}
            <span className="chat-file-counts">{summary.counts}</span>
          </>
        )}
      </button>
      {open && (
        <div id={id}>
          <ul className="chat-file-list" aria-label="Changed files">
            {shown.map((file) => (
              <FileRow
                key={file.open_path}
                file={file}
                reportId={item.id}
                scope={scope}
                onOpen={onOpen}
                onPreview={onPreview}
              />
            ))}
          </ul>
          {more > 0 && (
            <Button variant="ghost" size="xs" onClick={() => setAll(true)}>
              Show {more} more
            </Button>
          )}
          {commandEdits && (
            <p className="chat-file-error">Command edits not listed</p>
          )}
        </div>
      )}
    </div>
  );
}
