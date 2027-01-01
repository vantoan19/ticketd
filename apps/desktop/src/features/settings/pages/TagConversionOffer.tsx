import { useLayoutEffect, useRef, useState } from "react";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { DialogShell } from "@/components/ui/dialog-shell";
import { FailureAlert } from "@/components/ui/failure-alert";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { StatusMappingRows } from "@/features/workflow/StatusMappingRows";
import type { StatusMoves, Workflow } from "@/lib/api/workflow-contract";
import { TagChoiceIcon } from "@/features/tickets/TagChoiceIcon";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import {
  ticketTypesClient,
  type SetupPreview,
  type SetupAnswer,
  type SetupRequest,
  type TagConversionDecision,
  type TagConversionOffer as Offer,
  type TicketType,
} from "@/lib/api/ticket-types";
import { plural } from "@/lib/format";
import { ArrowRight, Tag } from "@/lib/icons";
import { skip, ticketTagVocabularyRead, useRead } from "@/lib/workspace-reads";
import "./tag-conversion.css";

type Row = NonNullable<SetupPreview["tag_conversion"]>["tags"][number];

export function CompatibilityWarning({ preview }: { preview: SetupPreview }) {
  const { older_devices: older, inactive_devices: inactive } = preview;
  if (!older.length && !inactive.length) return null;
  return (
    <Alert tone="attention">
      <AlertDescription>
        {older.map((device) => (
          <p key={device.id}>
            {device.name} runs an older ticketd. It can’t read tickets whose
            type somebody chose until you update it.
          </p>
        ))}
        {inactive.map((device) => (
          <p key={device.id}>
            {device.name} hasn’t synced for at least 30 days. Update it before
            using ticket types there.
          </p>
        ))}
      </AlertDescription>
    </Alert>
  );
}

export function TagConversionOffer({
  offer,
  types,
  workflows,
  changeSetup,
  onApplied,
  fallbackFocus,
}: {
  offer: Offer | undefined;
  types: readonly TicketType[];
  workflows: readonly Workflow[];
  changeSetup: (request: SetupRequest) => Promise<SetupAnswer>;
  onApplied: (
    result: Extract<SetupAnswer, { kind: "applied" }>,
    count: number,
  ) => void;
  fallbackFocus: () => HTMLElement | null;
}) {
  const reviewButton = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [group, setGroup] = useState<string | null>(null);
  const pending = useRef(false);
  const [busy, setBusy] = useState(false);
  const [preview, setPreview] = useState<SetupPreview | null>(null);
  const [edits, setEdits] = useState<Record<string, TagConversionDecision>>({});
  const [failure, setFailure] = useState<FailureDescription | null>(null);
  const [moves, setMoves] = useState<StatusMoves>({});
  const [changed, setChanged] = useState(false);
  const rowList = useRef<HTMLUListElement>(null);
  const mappingPanel = useRef<HTMLFieldSetElement>(null);
  const focusAfterReview = useRef<"tags" | "statuses" | null>(null);

  useLayoutEffect(() => {
    if (!open || busy || !focusAfterReview.current) return;
    const target =
      focusAfterReview.current === "statuses"
        ? mappingPanel.current?.querySelector<HTMLElement>('[role="combobox"]')
        : (rowList.current?.querySelector<HTMLElement>("[data-undecided]") ??
          rowList.current?.querySelector<HTMLElement>('[role="combobox"]'));
    focusAfterReview.current = null;
    target?.focus();
  }, [open, busy, preview]);

  const vocabulary = useRead(ticketTagVocabularyRead, open ? null : skip).value;
  const rows = preview?.tag_conversion?.tags ?? [];
  const decisions = rows.map((row) => edits[row.tag_id] ?? row.decision);
  const choices = rows.flatMap((row, index) => {
    const decision = decisions[index];
    if (!decision || (decision.kind === "new_type" && !decision.name.trim()))
      return [];
    return [
      {
        tag_id: row.tag_id,
        decision:
          decision.kind === "new_type"
            ? { ...decision, name: decision.name.trim() }
            : decision,
      },
    ];
  });
  const incomplete = rows.find(
    (row) => !choices.some(({ tag_id }) => tag_id === row.tag_id),
  );
  const count = choices.filter(
    ({ decision }) => decision.kind !== "keep_tag",
  ).length;

  function showReview(next: SetupPreview, changed: boolean) {
    if (next.mappings.length > 0) focusAfterReview.current = "statuses";
    else if (!preview || changed) focusAfterReview.current = "tags";
    setPreview(next);
    setEdits({});
    setMoves({});
    setChanged(changed);
  }

  async function run(action: string, operation: () => Promise<void>) {
    if (pending.current) return;
    pending.current = true;
    setBusy(true);
    setFailure(null);
    try {
      await operation();
    } catch (reason) {
      setFailure(describeFailure(reason, action));
    } finally {
      pending.current = false;
      setBusy(false);
    }
  }

  function loadReview(nextGroup: string) {
    setGroup(nextGroup);
    focusAfterReview.current = "tags";
    setOpen(true);
    setPreview(null);
    setChanged(false);
    return run("review the Type tags", async () => {
      showReview(
        await ticketTypesClient.preview({
          changes: [{ kind: "take_tags", choices: [] }],
        }),
        false,
      );
    });
  }

  function submit() {
    if (!preview) {
      if (group) void loadReview(group);
      return;
    }
    if (incomplete || !count) return;
    void run("turn the tags into ticket types", async () => {
      const request: SetupRequest = {
        changes: [{ kind: "take_tags", choices }],
      };
      let reviewed = preview;
      if (!reviewed.tag_conversion?.ready || Object.keys(edits).length > 0) {
        reviewed = await ticketTypesClient.preview(request);
        const expected = rows.map((row, index) => ({
          ...row,
          decision: choices[index]?.decision ?? row.decision,
        }));
        const impactChanged =
          JSON.stringify(expected) !==
            JSON.stringify(reviewed.tag_conversion?.tags) ||
          JSON.stringify(preview.older_devices) !==
            JSON.stringify(reviewed.older_devices) ||
          JSON.stringify(preview.inactive_devices) !==
            JSON.stringify(reviewed.inactive_devices);
        showReview(reviewed, impactChanged);
        if (
          impactChanged ||
          reviewed.mappings.length ||
          !reviewed.tag_conversion?.ready
        )
          return;
      }
      const overrides = Object.fromEntries(
        reviewed.mappings.flatMap(({ key, suggested, choices }) => {
          const move = moves[key];
          return move &&
            move !== suggested.id &&
            choices.some(({ id }) => id === move)
            ? [[key, move]]
            : [];
        }),
      );
      const answer = await changeSetup({
        ...request,
        basis: reviewed.basis,
        ...(Object.keys(overrides).length > 0 && { moves: overrides }),
      });
      if (answer.kind === "review") {
        showReview(answer, true);
        return;
      }
      setOpen(false);
      onApplied(answer, count);
    });
  }

  const incompleteDecision =
    incomplete && (edits[incomplete.tag_id] ?? incomplete.decision);
  const blockedReason = incomplete
    ? incompleteDecision?.kind === "new_type"
      ? `Enter a name for the new type for “${incomplete.name}”`
      : `Choose what “${incomplete.name}” becomes`
    : preview && !count
      ? "Choose at least one tag to turn into a type."
      : null;
  const submitLabel =
    count === 1 ? "Turn 1 tag into a type" : `Turn ${count} tags into types`;

  return (
    <>
      {offer && (
        <div className="tag-conversion-offer">
          <Alert presentation="callout" role="status">
            <div className="tag-conversion-offer-layout">
              <Tag size={16} />
              <p className="tag-conversion-offer-text">
                Your tag group <strong>{offer.group_name}</strong> already sorts{" "}
                {plural(offer.ticket_count, "ticket")}.{" "}
                {offer.tag_count === 1
                  ? "Its tag can become a ticket type."
                  : `Its ${offer.tag_count} tags can become ticket types.`}
              </p>
              <Button
                ref={reviewButton}
                data-focus-target=""
                size="sm"
                variant="outline"
                onClick={() => void loadReview(offer.group_name)}
              >
                Review…
              </Button>
            </div>
          </Alert>
        </div>
      )}
      {group && (
        <DialogShell
          open={open}
          onOpenChange={setOpen}
          resolveReturnFocus={() => reviewButton.current ?? fallbackFocus()}
          title={`Turn your ${group} tags into ticket types?`}
          primaryLabel={
            preview
              ? rows.length
                ? submitLabel
                : null
              : failure
                ? "Retry review"
                : "Review…"
          }
          blockedReason={blockedReason}
          busy={busy}
          onSubmit={submit}
          error={failure && <FailureAlert failure={failure} size="compact" />}
        >
          {!preview && busy && <p role="status">Reviewing tags…</p>}
          {changed && (
            <Alert tone="attention" size="compact">
              <AlertDescription>
                The impact changed. Review these choices again.
              </AlertDescription>
            </Alert>
          )}
          {preview && !rows.length && (
            <p>There are no Type tags left to turn into ticket types.</p>
          )}
          {rows.length > 0 && (
            <>
              <section className="grid gap-2">
                <h3 className="text-sm text-muted-foreground">
                  What each tag becomes
                </h3>
                <ul
                  ref={rowList}
                  className="settings-list"
                  aria-label="What each tag becomes"
                >
                  {rows.map((row, index) => {
                    const appearance = vocabulary?.tags.find(
                      ({ id }) => id === row.tag_id,
                    );
                    return (
                      <ConversionRow
                        key={row.tag_id}
                        row={row}
                        decision={decisions[index] ?? null}
                        types={types}
                        appearance={appearance}
                        busy={busy}
                        onChange={(decision) => {
                          setEdits((previous) => ({
                            ...previous,
                            [row.tag_id]: decision,
                          }));
                          setFailure(null);
                        }}
                      />
                    );
                  })}
                </ul>
              </section>
              <div className="grid gap-2 text-sm">
                <p>
                  A ticket keeps its status when its new workflow has it, and
                  otherwise goes to the closest step.
                </p>
                <p>
                  Commands, filters, fields and Automations that use these tags
                  use the types from now on.
                </p>
                <p>
                  A restore point is saved first. Your other tags stay as they
                  are. Documents and Files keep their tags.
                </p>
                <p>
                  Projects with their own statuses keep them until you choose
                  the Workspace’s workflows there.
                </p>
              </div>
              {preview &&
                preview.mappings.length > 0 &&
                Object.keys(edits).length === 0 && (
                  <fieldset
                    ref={mappingPanel}
                    className="grid gap-2"
                    disabled={busy}
                  >
                    <legend className="text-sm text-muted-foreground">
                      Where tickets go
                    </legend>
                    <StatusMappingRows
                      mappings={preview.mappings}
                      moves={moves}
                      onChange={(key, status) => {
                        setMoves((current) => ({ ...current, [key]: status }));
                        setFailure(null);
                      }}
                      workflowName={(id) =>
                        workflows.find((workflow) => workflow.id === id)?.name
                      }
                    />
                  </fieldset>
                )}
              {preview && <CompatibilityWarning preview={preview} />}
            </>
          )}
        </DialogShell>
      )}
    </>
  );
}

function ConversionRow({
  row,
  decision,
  types,
  appearance,
  busy,
  onChange,
}: {
  row: Row;
  decision: TagConversionDecision | null;
  types: readonly TicketType[];
  appearance:
    | Pick<React.ComponentProps<typeof TagChoiceIcon>, "color" | "icon">
    | undefined;
  busy: boolean;
  onChange: (decision: TagConversionDecision) => void;
}) {
  const key =
    decision?.kind === "existing_type"
      ? `type:${decision.type_id}`
      : (decision?.kind ?? "");
  const counts = [
    row.field_count > 0 && plural(row.field_count, "field"),
    row.automation_count > 0 && plural(row.automation_count, "Automation"),
  ]
    .filter(Boolean)
    .join(" · ");
  const keeps = row.keeps_chosen_type_count;
  return (
    <li className="tag-conversion-row">
      <div className="tag-conversion-source">
        <TagChoiceIcon {...appearance} />
        <span className="tag-conversion-name">{row.name}</span>
        <small className="tag-conversion-count">
          {plural(row.ticket_count, "ticket")}
        </small>
      </div>
      <ArrowRight size={14} className="text-muted-foreground" />
      <div className="grid min-w-0 gap-1">
        <Select
          value={key}
          disabled={busy}
          onValueChange={(value) => {
            if (value === "new_type") {
              onChange({
                kind: "new_type",
                name:
                  row.decision?.kind === "new_type"
                    ? row.decision.name
                    : row.name,
              });
            } else if (value === "keep_tag") {
              onChange({ kind: "keep_tag" });
            } else {
              onChange({ kind: "existing_type", type_id: value.slice(5) });
            }
          }}
        >
          <SelectTrigger
            data-undecided={decision === null ? "" : undefined}
            size="compact"
            className="w-full"
            aria-label={`${row.name} becomes`}
          >
            <SelectValue
              placeholder={
                <>
                  <TagChoiceIcon size="small" color="orange" />
                  Choose…
                </>
              }
            />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="new_type">New ticket type</SelectItem>
            {types.map((type) => (
              <SelectItem key={type.id} value={`type:${type.id}`}>
                <TagChoiceIcon
                  size="small"
                  color={type.color}
                  icon={
                    type.icon ? { kind: "builtin", glyph: type.icon } : null
                  }
                />
                {type.name}
              </SelectItem>
            ))}
            <SelectItem value="keep_tag">Stays a tag</SelectItem>
          </SelectContent>
        </Select>
        {decision?.kind === "new_type" && (
          <Input
            aria-label={`New type name for ${row.name}`}
            value={decision.name}
            readOnly={busy}
            onChange={(event) =>
              onChange({ kind: "new_type", name: event.target.value })
            }
          />
        )}
      </div>
      {(counts || keeps > 0) && (
        <div className="tag-conversion-details text-xs text-muted-foreground">
          {counts && <p>{counts}</p>}
          {keeps > 0 && (
            <p>
              {plural(keeps, "ticket")}{" "}
              {keeps === 1 ? "keeps its type" : "keep their types"}
            </p>
          )}
        </div>
      )}
    </li>
  );
}
