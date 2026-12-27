import { useExampleDialog } from "./use-example-dialog";
import { useId, useRef, useState } from "react";
import { FileText, Trash2 } from "lucide-react";
import { Button } from "@/components/ui/button";
import { ManagementPage, PageHeader } from "@/components/ui/page-header";
import { Item } from "@/components/ui/item";
import { DialogShell } from "@/components/ui/dialog-shell";
import { Field, FieldLabel, FieldError } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { FailureAlert } from "@/components/ui/failure-alert";
import { EmptyState } from "@/components/ui/empty-state";

type Report = { id: number; title: string };
type Operation =
  { kind: "create" } | { kind: "edit" | "delete"; report: Report };
const reports = [
  { id: 1, title: "Weekly review" },
  { id: 2, title: "Release checklist" },
];

export function ReportManager({
  start,
  failDelete,
}: {
  start: "create" | "edit" | "delete";
  failDelete: boolean;
}) {
  const [items, setItems] = useState(reports);
  const [operation, setOperation] = useState<Operation>({ kind: "create" });
  const [drafts, setDrafts] = useState<Record<string, string>>({});
  const draftKey = operation.kind === "create" ? "create" : operation.report.id;
  const draft =
    drafts[draftKey] ?? items.find((item) => item.id === draftKey)?.title ?? "";

  function clearDraft() {
    const next = { ...drafts };
    delete next[draftKey];
    setDrafts(next);
  }
  const { dialog, show, close } = useExampleDialog();
  const [failed, setFailed] = useState(false);
  const [result, setResult] = useState("");
  const nextId = useRef(reports.length + 1);
  const newReport = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const fieldId = useId();
  const errorId = useId();
  const removing = operation.kind === "delete";
  const name = draft.trim();
  const duplicate = items.some(
    (item) =>
      (operation.kind === "create" || item.id !== operation.report.id) &&
      item.title.toLowerCase() === name.toLowerCase(),
  );
  const issue = removing
    ? null
    : !name
      ? "Enter a report title."
      : duplicate
        ? "Choose a different title."
        : null;

  function begin(action: Operation) {
    if (!show()) return;
    setOperation(action);
    setFailed(false);
    setResult("");
  }

  function submit() {
    if (issue) return;
    if (operation.kind === "delete") {
      if (failDelete && !failed) {
        setFailed(true);
        return;
      }
      setItems(items.filter((item) => item.id !== operation.report.id));
      setResult("Deleted " + operation.report.title);
      close(clearDraft);
      return;
    }
    close(() => {
      if (operation.kind === "edit") {
        setItems(
          items.map((item) =>
            item.id === operation.report.id ? { ...item, title: name } : item,
          ),
        );
        setResult("Saved " + name);
      } else {
        setItems([...items, { id: nextId.current++, title: name }]);
        setResult("Created " + name);
      }
      clearDraft();
    });
  }

  return (
    <div className="flex h-96 min-w-0 flex-col">
      <ManagementPage aria-labelledby={titleId}>
        <PageHeader
          titleId={titleId}
          title="Reports"
          count={items.length}
          lede={
            start === "create"
              ? "Create a report with a unique title."
              : start === "edit"
                ? "Escape keeps a draft. Cancel discards it."
                : failDelete
                  ? "Delete a report. The first attempt fails so you can retry."
                  : "Deletion removes only this sample report."
          }
          wrapActions
          actions={
            <Button
              ref={newReport}
              size="sm"
              onClick={() => begin({ kind: "create" })}
            >
              New report
            </Button>
          }
        />
        {items.length === 0 ? (
          <EmptyState
            title="No reports yet"
            description="Reports you create appear here."
            icon={<FileText />}
          />
        ) : (
          <ul aria-label="Reports">
            {items.map((item) => (
              <Item key={item.id} asChild>
                <li className="flex flex-wrap items-center gap-2">
                  <FileText className="size-4" aria-hidden="true" />
                  <span className="min-w-0 flex-1 wrap-anywhere">
                    {item.title}
                  </span>
                  <Button
                    size="sm"
                    variant="outline"
                    aria-label={"Edit " + item.title}
                    onClick={() => begin({ kind: "edit", report: item })}
                  >
                    Edit
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    aria-label={"Delete " + item.title}
                    onClick={() => begin({ kind: "delete", report: item })}
                  >
                    Delete
                  </Button>
                </li>
              </Item>
            ))}
          </ul>
        )}
        <p role="status" className="mt-3 text-sm text-muted-foreground">
          {result}
        </p>
      </ManagementPage>
      <DialogShell
        {...dialog}
        onCancel={() => {
          if (!removing) close(clearDraft);
        }}
        size={removing ? "sm" : "md"}
        title={
          removing
            ? "Delete “" + operation.report.title + "”?"
            : operation.kind === "create"
              ? "New report"
              : "Edit report"
        }
        description={
          removing
            ? "This permanently removes the sample report. Source tickets stay in place."
            : "Choose a title that distinguishes this report from the others."
        }
        blockedReason={issue ? "Resolve the title issue to continue." : null}
        primaryLabel={
          removing
            ? "Delete report"
            : operation.kind === "create"
              ? "Create report"
              : "Save changes"
        }
        primaryVariant={removing ? "destructive" : "default"}
        primaryIcon={removing ? <Trash2 aria-hidden="true" /> : null}
        resolveReturnFocus={() =>
          removing && !items.some((item) => item.id === operation.report.id)
            ? newReport.current
            : null
        }
        onSubmit={submit}
        error={
          failed && (
            <FailureAlert
              failure={{
                code: "unavailable",
                title: "Couldn't delete the report",
                sentence:
                  "The service was unavailable. Your report is still here.",
                action: "retry",
                details: "",
              }}
              size="compact"
              onRetry={submit}
            />
          )
        }
      >
        {!removing && (
          <Field>
            <FieldLabel htmlFor={fieldId}>Report title</FieldLabel>
            <Input
              required
              id={fieldId}
              aria-invalid={!!issue}
              aria-describedby={issue ? errorId : undefined}
              value={draft}
              onChange={(event) =>
                setDrafts({ ...drafts, [draftKey]: event.target.value })
              }
            />
            {issue && <FieldError id={errorId}>{issue}</FieldError>}
          </Field>
        )}
      </DialogShell>
    </div>
  );
}
