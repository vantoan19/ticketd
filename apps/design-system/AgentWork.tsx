import { useExampleDialog } from "./use-example-dialog";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { MessageSquare, PanelLeftClose, PanelLeftOpen } from "lucide-react";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Disclosure } from "@/components/ui/disclosure";
import { Field, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { FailureAlert } from "@/components/ui/failure-alert";
import { PaneHeader, ReturnCrumb } from "@/components/ui/list-header";
import { ChatStatus } from "@/features/chats/ChatStatus";
import type { Activity, ChatStatus as Status } from "@/features/chats/client";
import { InlineDiffView } from "@/features/chats/InlineDiffView";
import { OutputBox } from "@/features/chats/OutputBox";
import { PlanSteps } from "@/features/chats/TurnReports";
import { SendButton } from "@/features/chats/SendButton";
import { installWidthQueries } from "@/lib/width-queries";
import { useNarrowPane } from "@/features/tickets/useNarrowPane";
import "@/features/chats/chats.css";

type Start =
  "new" | "working" | "question" | "review" | "failed" | "interrupted";
type Stage = Start | "returned" | "approved";
const status: Record<
  Stage,
  { rank: Status["rank"]; word: string; activity: Activity }
> = {
  new: { rank: "idle", word: "Ready to start", activity: "idle" },
  working: { rank: "working", word: "Working", activity: "working" },
  question: { rank: "question", word: "Question", activity: "waiting" },
  review: { rank: "approval", word: "Approval needed", activity: "waiting" },
  interrupted: { rank: "idle", word: "Interrupted", activity: "interrupted" },
  failed: { rank: "failed", word: "Verification failed", activity: "failed" },
  returned: { rank: "idle", word: "Changes requested", activity: "idle" },
  approved: { rank: "done", word: "Done", activity: "idle" },
};

function ToolResult({ evidence = false }: { evidence?: boolean }) {
  const id = useId();
  const [open, setOpen] = useState(false);
  return (
    <Disclosure
      label={evidence ? "View evidence" : "Read report"}
      open={open}
      onOpenChange={setOpen}
      closeOnEscape
    >
      {open && (
        <OutputBox
          id={id}
          command={evidence ? "npm test -- report" : "cat report.md"}
          output={
            evidence
              ? "Title ✓\nDates ✓\nSummary ✓\n3 passed, 0 failed"
              : "# Weekly review\n2 of 3 checks passed.\n\nPending review: compare the completion dates with the entries under planning/weekly/reports/operations/2026/november/final/weekly-status.md."
          }
        />
      )}
    </Disclosure>
  );
}

function ReviewDialog({
  review,
  replacement,
  version,
  onDecision,
}: {
  review: ReturnType<typeof useExampleDialog>;
  replacement: string;
  version: number;
  onDecision: (comment: string) => void;
}) {
  const [comment, setComment] = useState("");
  const field = useId();
  const note = comment.trim();
  function decide() {
    review.close(() => {
      onDecision(note);
      setComment("");
    });
  }
  return (
    <DialogShell
      size="lg"
      title="Review report.md"
      {...review.dialog}
      description={`Version ${version} proposed by the agent. Approve this version or send it back with a comment.`}
      primaryLabel="Approve changes"
      onCancel={() => review.close(() => setComment(""))}
      blockedReason={
        note ? "Send back your comment or clear it to approve." : null
      }
      onSubmit={decide}
      footerLeading={
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={!note}
          onClick={decide}
        >
          Send back
        </Button>
      }
    >
      <div className="grid min-w-0 gap-4">
        <InlineDiffView
          canReview={false}
          showFileHeaders={false}
          variant="chat"
          diff={{
            path: "report.md",
            binary: false,
            hunks: [
              {
                old_start: 2,
                old_count: 1,
                new_start: 2,
                new_count: 1,
                lines: [
                  { kind: "remove", text: "2 of 3 checks passed." },
                  { kind: "add", text: replacement },
                ],
              },
            ],
          }}
        />
        <Field>
          <FieldLabel htmlFor={field}>Review comment</FieldLabel>
          <Textarea
            id={field}
            value={comment}
            placeholder="Include the date"
            onChange={(event) => setComment(event.target.value)}
          />
        </Field>
      </div>
    </DialogShell>
  );
}

function UserMessage({ text }: { text: string }) {
  return (
    <div className="chat-you-part">
      <div className="flex flex-col items-end">
        <div className="chat-you-box">
          <div className="chat-you">
            <span className="sr-only">You</span>
            <span>{text}</span>
          </div>
        </div>
      </div>
    </div>
  );
}
function SampleTurn({ start }: { start: Start }) {
  const [stage, setStage] = useState<Stage>(start);
  const [message, setMessage] = useState(
    "Check the weekly report and update its summary.",
  );
  const [includeCount, setIncludeCount] = useState(true);

  const review = useExampleDialog();
  const [notes, setNotes] = useState<string[]>([]);
  const current = status[stage];
  const checked =
    stage === "review" || stage === "returned" || stage === "approved";
  const answered = checked || stage === "failed";
  const revision = notes.length > 0 && stage !== "returned" ? "May 8 · " : "";
  const replacement =
    revision + (includeCount ? "3 of 3 checks passed." : "All checks passed.");
  const result = useRef<HTMLDivElement>(null);
  const latest = useRef<HTMLDivElement>(null);
  const previous = useRef(stage);

  useLayoutEffect(() => {
    if (previous.current === stage) return;
    previous.current = stage;
    latest.current?.scrollIntoView({ block: "nearest" });
    if (stage !== "new") result.current?.focus({ preventScroll: true });
  }, [stage]);

  function answer(count: boolean) {
    setIncludeCount(count);
    setStage("review");
  }
  function startTask() {
    if (message.trim()) setStage("working");
  }
  return (
    <>
      <div className="chat-reading">
        <div
          className="chat-scroll q-scroll"
          role="region"
          aria-label="Conversation"
          tabIndex={0}
        >
          <div className="chat-col">
            {stage === "new" ? (
              <div className="grid gap-2">
                <h2 className="font-medium">Check a report with an agent</h2>
                <p className="text-sm text-muted-foreground">
                  Start a rehearsal with the sample request. Messages, tool
                  output and evidence stay local. No commands run.
                </p>
              </div>
            ) : (
              <>
                <div className="chat-part" data-kind="user">
                  <UserMessage text={message} />
                </div>
                <div className="grid min-w-0 gap-3 text-sm">
                  <PlanSteps
                    steps={[
                      { text: "Read the weekly report", status: "completed" },
                      {
                        text: "Verify three checks",
                        status: checked
                          ? "completed"
                          : stage === "failed"
                            ? "pending"
                            : "in_progress",
                      },
                      {
                        text: "Review the summary",
                        status:
                          stage === "approved"
                            ? "completed"
                            : checked
                              ? "in_progress"
                              : "pending",
                      },
                    ]}
                    {...(stage === "interrupted" || stage === "failed"
                      ? { open: "Not finished" as const }
                      : {})}
                  />
                  <ToolResult />
                  {answered && (
                    <>
                      <p>
                        The agent asked how the summary should describe the
                        results.
                      </p>
                      <UserMessage
                        text={
                          includeCount
                            ? "Include the count"
                            : "Use a short summary"
                        }
                      />
                    </>
                  )}
                  {checked && (
                    <>
                      <div className="chat-ai">
                        <div className="markdown-document">
                          <p>
                            All three checks passed. I updated the summary in
                            report.md.
                          </p>
                        </div>
                      </div>
                      <ToolResult evidence />
                    </>
                  )}
                  {notes.map((text, index) => (
                    <UserMessage key={index} text={text} />
                  ))}
                  {revision && (
                    <p>I added the sample review date to the summary.</p>
                  )}
                </div>
              </>
            )}
            <div ref={latest} />
          </div>
        </div>
      </div>
      <div className="chat-dock text-sm">
        <div
          role="status"
          tabIndex={-1}
          ref={result}
          className="flex items-center gap-2"
        >
          <ChatStatus
            key={stage}
            activity={current.activity}
            status={{ rank: current.rank, word: current.word, unseen: false }}
            spinner
          />
          {stage === "approved" && <span>Changes approved</span>}
        </div>
        {stage === "new" && (
          <form
            className="flex flex-wrap items-center gap-2"
            onSubmit={(event) => {
              event.preventDefault();
              startTask();
            }}
          >
            <Input
              aria-label="Message"
              className="min-w-0 flex-1 basis-48"
              value={message}
              onChange={(event) => setMessage(event.target.value)}
            />
            <SendButton
              controls={{ send: "start", enabled: Boolean(message.trim()) }}
              busy={false}
              onQueue={startTask}
              onSteer={startTask}
            />
          </form>
        )}
        {stage === "working" && (
          <div className="flex flex-wrap items-center gap-2">
            <p className="min-w-0 flex-1 basis-48">
              The report lists two successful checks. Continue the sample run or
              simulate an interruption.
            </p>
            <Button
              size="sm"
              variant="outline"
              onClick={() => setStage("interrupted")}
            >
              Interrupt
            </Button>
            <Button size="sm" onClick={() => setStage("question")}>
              Continue
            </Button>
          </div>
        )}
        {stage === "question" && (
          <div className="grid gap-2">
            <p>Agent question: How should the summary describe the results?</p>
            <div className="flex flex-wrap justify-end gap-2">
              <Button size="sm" variant="outline" onClick={() => answer(false)}>
                Use a short summary
              </Button>
              <Button size="sm" onClick={() => answer(true)}>
                Include the count
              </Button>
            </div>
          </div>
        )}
        {(stage === "interrupted" || stage === "returned") && (
          <div className="flex flex-wrap items-center gap-2">
            <p className="flex-1 basis-48">
              {stage === "interrupted"
                ? "The session stopped after reading the report. Resume at verification."
                : "The comment is saved. Resume to see the sample revision."}
            </p>
            <Button
              size="sm"
              onClick={() =>
                setStage(stage === "interrupted" ? "question" : "review")
              }
            >
              Resume work
            </Button>
          </div>
        )}
        {stage === "failed" && (
          <FailureAlert
            failure={{
              code: "unavailable",
              title: "Couldn't verify the report",
              sentence:
                "The check stopped before it returned a result. Your answer is saved.",
              details: "report.test • interrupted",
              action: "retry",
            }}
            onRetry={() => setStage("review")}
          />
        )}
        {stage === "review" && (
          <div className="flex flex-wrap items-center gap-2">
            <p className="flex-1 basis-48">
              Review the proposed summary before approving.
            </p>
            <Button size="sm" onClick={review.show}>
              Review changes
            </Button>
          </div>
        )}
        {stage === "approved" && <p>{replacement}</p>}
      </div>
      <ReviewDialog
        review={review}
        replacement={replacement}
        version={notes.length + 1}
        onDecision={(comment) => {
          if (comment) {
            setNotes([...notes, comment]);

            setStage("returned");
          } else setStage("approved");
        }}
      />
    </>
  );
}

export function AgentWork({
  start,
  stacked,
}: {
  start: Start;
  stacked: boolean;
}) {
  const root = useRef<HTMLDivElement>(null);
  const narrow = useNarrowPane(root, 780);
  const compact = useNarrowPane(root, 1200);
  const single = narrow || stacked;
  const [override, setOverride] = useState<boolean | null>(null);
  const rail = !single && (override ?? compact);
  const [showList, setShowList] = useState(false);
  const selected = useRef<HTMLButtonElement>(null);
  const detail = useRef<HTMLElement>(null);
  const listOnly = single && showList;
  useLayoutEffect(() => {
    const workspace = root.current;
    if (workspace) return installWidthQueries(workspace);
  }, []);
  useLayoutEffect(() => {
    if (listOnly) selected.current?.focus();
  }, [listOnly]);
  function openChat() {
    setShowList(false);
    requestAnimationFrame(() => detail.current?.focus());
  }
  return (
    <div ref={root} className="flex h-dvh min-w-0">
      {(!single || listOnly) && (
        <nav
          aria-label="Chats"
          className={
            single
              ? "w-full"
              : rail
                ? "w-12 shrink-0 border-r"
                : "w-68 shrink-0 border-r"
          }
        >
          {rail ? (
            <div className="grid justify-items-center gap-2 py-2">
              <IconButton
                label="Expand chats"
                onClick={() => setOverride(false)}
              >
                <PanelLeftOpen />
              </IconButton>
              <IconButton
                label="Report checks"
                aria-current="page"
                onClick={openChat}
              >
                <MessageSquare />
              </IconButton>
            </div>
          ) : (
            <>
              <PaneHeader
                title="Chats"
                actions={
                  !single && (
                    <IconButton
                      label="Collapse chats"
                      onClick={() => setOverride(true)}
                    >
                      <PanelLeftClose />
                    </IconButton>
                  )
                }
              />
              <div className="p-2">
                <Button
                  ref={selected}
                  aria-current="page"
                  variant="ghost"
                  className="w-full justify-start"
                  onClick={openChat}
                >
                  <MessageSquare aria-hidden />
                  Report checks
                </Button>
              </div>
            </>
          )}
        </nav>
      )}
      <div hidden={listOnly} className="min-w-0 flex-1">
        <section
          className="chat-pane"
          tabIndex={-1}
          aria-label="Report checks"
          ref={detail}
        >
          <PaneHeader
            title="Report checks"
            leading={
              single && (
                <ReturnCrumb
                  origin="Chats"
                  separator={false}
                  onReturn={() => setShowList(true)}
                />
              )
            }
          />
          <SampleTurn key={start} start={start} />
        </section>
      </div>
    </div>
  );
}
