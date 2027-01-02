import { useEffect, useRef, useState } from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { DialogShell } from "@/components/ui/dialog-shell";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { Disclosure } from "@/components/ui/disclosure";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useStatusLine } from "@/components/ui/use-status-line";
import type { Project } from "@/lib/api/client";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { useWrote } from "@/lib/workspace-reads/use-wrote";
import {
  useWorkflowCounts,
  useWorkflowSetup,
} from "@/lib/workspace-reads/workflow-setup";
import { AddsTable } from "./AddsTable";
import { forgetAdded, rememberAdded, tookBack } from "./added";
import {
  templatesClient,
  type TemplateChoice,
  type TemplatePart,
  type TemplatePreview,
} from "./api";
import {
  agentNeedsLine,
  cannotWork,
  dialogRows,
  followsLine,
  emptyChoice,
  renamedField,
} from "./choice";
import type { Template } from "./template-file";
import { TypesTable, type YourType } from "./TypesTable";
import "./templates.css";

const WORKSPACE = "workspace";
const words = new Intl.ListFormat("en-US");

/** What adding a template would do here, asked before it does it. */
export function UseDialog({
  template,
  without,
  projects,
  onClose,
  onAdded,
}: {
  template: Template;
  without: readonly TemplatePart[];
  projects: readonly Project[];
  onClose: () => void;
  onAdded: () => void;
}) {
  const [choice, setChoice] = useState<TemplateChoice>(() =>
    emptyChoice(without),
  );
  const [moves, setMoves] = useState<Record<string, string>>({});
  const [preview, setPreview] = useState<TemplatePreview | null>(null);
  // Rows stay while a newer preview is read, so a field keeps focus.
  const [previewed, setPreviewed] = useState<TemplateChoice | null>(null);
  const stale = previewed !== choice;
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [busy, setBusy] = useState(false);
  const [changed, setChanged] = useState(false);
  const request = useRef<{ id: string; key: string } | null>(null);
  const wrote = useWrote();
  const line = useStatusLine();
  const setup = useWorkflowSetup();
  const counts = useWorkflowCounts(choice.project);

  useEffect(() => {
    let current = true;
    templatesClient.preview(template.file, choice).then(
      (next) => {
        if (!current) return;
        setPreview(next);
        setPreviewed(choice);
        setFailure(null);
      },
      (reason: unknown) => {
        if (current)
          setFailure(describeFailure(reason, "preview the template"));
      },
    );
    return () => {
      current = false;
    };
  }, [template, choice]);

  const open = projects.filter(({ archived }) => !archived);
  const project = projects.find(({ id }) => id === choice.project);
  const where = project?.name ?? "Workspace";

  async function use() {
    if (!preview || busy) return;
    setBusy(true);
    setFailure(null);
    const chosen = Object.keys(moves).length ? { ...choice, moves } : choice;
    // A retry after an uncertain bridge failure replays the same request.
    const key = JSON.stringify([chosen, preview.basis]);
    if (request.current?.key !== key)
      request.current = { id: crypto.randomUUID(), key };
    try {
      // The basis covers the choice, so a choice of steps is previewed first.
      const basis =
        chosen === choice
          ? preview.basis
          : (await templatesClient.preview(template.file, chosen)).basis;
      const answer = await templatesClient.use(
        request.current.id,
        template.file,
        chosen,
        basis,
      );
      if (answer.kind === "review") {
        setPreview(answer);
        setChanged(true);
        return;
      }
      void wrote();
      const used = answer.id;
      if (used)
        rememberAdded(template.id, {
          id: used,
          where,
          project: choice.project,
          workflows: answer.workflows ?? [],
          needs: answer.preview.needs,
          rows: dialogRows(answer.preview, template),
          types: [
            ...answer.preview.added
              .filter(({ part }) => part === "types")
              .map(({ name }) => name),
            ...choice.take,
          ],
          taken: choice.take,
          follows: choice.project
            ? followsLine(
                template,
                where,
                answer.preview.added
                  .filter(
                    ({ part, name }) =>
                      part === "types" && !choice.take.includes(name),
                  )
                  .map(({ name }) => name),
                yours
                  .filter(({ taken }) => taken)
                  .map(({ name, current }) => ({ name, elsewhere: current })),
              )
            : null,
        });
      line.show({
        message: used
          ? `Added ${template.data.name} to ${where}`
          : (answer.message ?? "All available parts are already there."),
        ...(used && {
          undo: async () => {
            const { notices } = await templatesClient.undo(
              crypto.randomUUID(),
              used,
            );
            forgetAdded(used);
            void wrote();
            line.show(tookBack(template.data.name, notices));
          },
        }),
      });
      onAdded();
    } catch (reason) {
      setFailure(describeFailure(reason, "add the template"));
    } finally {
      setBusy(false);
    }
  }

  const types = setup.value?.ticket_types ?? [];
  const yours = (preview?.existing ?? [])
    .filter(({ part }) => part === "types")
    .flatMap(({ name }): YourType[] => {
      const mine = types.find(
        (type) => type.name.toLowerCase() === name.toLowerCase(),
      );
      const theirs = template.data.types.find(
        (type) => type.name.toLowerCase() === name.toLowerCase(),
      );
      if (!mine || !theirs?.workflow) return [];
      const current = setup.value?.workflows.find(
        ({ id }) => id === mine.workflow_id,
      )?.name;
      return [
        {
          name,
          mine,
          workflow: theirs.workflow,
          current: current ?? "Everyday",
          count: counts.value?.ticket_types[mine.id] ?? 0,
          taken: choice.take.includes(name),
          asks: (preview?.added ?? [])
            .filter(
              (entry) =>
                entry.part === "fields" && theirs.fields.includes(entry.name),
            )
            .map((entry) => entry.name),
        },
      ];
    });
  const conflicts = preview?.conflicts ?? [];
  const renames = new Set(Object.keys(choice.rename_fields));
  const fieldRows = template.data.fields.filter(
    ({ name }) =>
      renames.has(name.toLowerCase()) ||
      conflicts.some(
        (entry) =>
          entry.part === "fields" &&
          renamedField(template, choice, entry.name) === name,
      ),
  );
  const others = conflicts.filter((entry) => entry.part !== "fields");
  const rows = preview ? dialogRows(preview, template) : [];
  const limit = preview ? cannotWork(preview) : null;
  const waiting = agentNeedsLine(preview?.needs);
  const nothing = preview !== null && preview.added.length === 0;

  return (
    <DialogShell
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      title={`Use ${template.data.name}`}
      description="You get a copy. Everything in it is yours to change."
      primaryLabel={`Use in ${where}`}
      blockedReason={
        !preview
          ? "Reading what it would add."
          : conflicts.length
            ? "Resolve what is listed above first."
            : nothing
              ? "All available parts are already there."
              : null
      }
      busy={busy || stale}
      preventDismiss={busy}
      onSubmit={() => void use()}
      footerNote="You can undo this until you use or change it."
      error={failure && <FailureAlert failure={failure} />}
    >
      <div className="tpl tpl-use">
        {changed && (
          <Alert tone="attention">
            <AlertDescription>
              The Workspace changed. Review what it adds now.
            </AlertDescription>
          </Alert>
        )}
        <div className="tpl-use-where">
          <span>Add it to</span>
          <Select
            value={choice.project ?? WORKSPACE}
            onValueChange={(value) => {
              setMoves({});
              setChoice({
                ...choice,
                project: value === WORKSPACE ? null : value,
                take: [],
              });
            }}
          >
            <SelectTrigger size="sm" aria-label="Add it to">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={WORKSPACE}>
                <DesktopIcon name="Globe" size={14} />
                Workspace
              </SelectItem>
              {open.map(({ id, name }) => (
                <SelectItem key={id} value={id}>
                  <DesktopIcon name="Folder" size={14} />
                  {name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <p>
            {project
              ? `Its workflows, fields and instructions are for ${project.name} only.`
              : open.length && open.length <= 3
                ? `For ${words.format([...open.map(({ name }) => name), "tickets without a Project"])}.`
                : "For every Project, and tickets without one."}
          </p>
        </div>

        {yours.length > 0 && (
          <section className="tpl-use-part">
            <h3>
              Your {words.format(yours.map((type) => type.name))}{" "}
              {yours.length === 1 ? "stays as it is" : "stay as they are"},
              unless {yours.length === 1 ? "it takes" : "they take"} the new
              workflow.
            </h3>
            <TypesTable
              types={yours}
              mappings={preview?.setup?.mappings ?? []}
              moves={moves}
              onTake={(name, taken) => {
                setMoves({});
                setChoice({
                  ...choice,
                  take: taken
                    ? [...choice.take, name]
                    : choice.take.filter((other) => other !== name),
                });
              }}
              onMove={(key, status) => setMoves({ ...moves, [key]: status })}
            />
          </section>
        )}

        {fieldRows.map(({ name }) => (
          <section className="tpl-use-part" key={name}>
            <h3 className="tpl-rename-head">
              {where} already has a field named {name}
            </h3>
            <label className="tpl-rename">
              <span>{where} keeps its own. Name the new one</span>
              <Input
                aria-label={`New name for ${name}`}
                defaultValue={choice.rename_fields[name.toLowerCase()] ?? ""}
                onBlur={(event) => {
                  const next = event.target.value.trim();
                  const key = name.toLowerCase();
                  if (next === (choice.rename_fields[key] ?? "")) return;
                  const rename_fields = { ...choice.rename_fields };
                  if (next) rename_fields[key] = next;
                  else delete rename_fields[key];
                  setChoice({ ...choice, rename_fields });
                }}
                onKeyDown={(event) => {
                  if (event.key !== "Enter") return;
                  event.preventDefault();
                  event.currentTarget.blur();
                }}
              />
            </label>
          </section>
        ))}

        {others.length > 0 && (
          <Alert tone="attention">
            <AlertDescription>
              {others.map((entry) => (
                <p key={`${entry.part}:${entry.name}`}>
                  {entry.name}: {String(entry.detail)}
                </p>
              ))}
            </AlertDescription>
          </Alert>
        )}

        {rows.length > 0 && (
          <section className="tpl-use-part">
            <Disclosure label="What it adds">
              <AddsTable rows={rows} />
            </Disclosure>
          </section>
        )}

        {waiting && <p className="tpl-use-note">{waiting}</p>}
        {limit && <p className="tpl-use-note">{limit}</p>}
        <p className="tpl-use-note">
          It makes no tickets and no Plans. Your own instructions stay as they
          are.
        </p>
      </div>
    </DialogShell>
  );
}
