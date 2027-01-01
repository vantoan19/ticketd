import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { Button } from "@/components/ui/button";
import { DesktopIcon } from "@/components/ui/desktop-icon";
import { FailureState } from "@/components/ui/failure-alert";
import { attachments, type AttachmentRevision } from "@/lib/api/attachments";
import {
  describeFailure,
  type FailureDescription,
} from "@/lib/api/describe-failure";
import { plural } from "@/lib/format";
import { alignLines, diffLines } from "@/features/sync-review/text-diff";
import { PreviewLoading } from "./PreviewState";
import { PreviewStage } from "./PreviewStage";
import { parseCsv, type CsvTable } from "./csv-table";
import type { Preview } from "./use-attachment-preview";
import "./compare-file-versions.css";

export type FileVersionPair = {
  before: AttachmentRevision;
  now: AttachmentRevision;
};

type VersionSide = "Before" | "Now";

const MAX_TEXT_LENGTH = 250_000;
const MAX_LINES = 5_000;
const MAX_TABLE_CELLS = 20_000;

function limitText(text: string) {
  return text.slice(-MAX_TEXT_LENGTH).split("\n").slice(-MAX_LINES).join("\n");
}

export function CompareFileVersions({
  before,
  now,
  pair,
  active = true,
  stageRef,
  toolbar,
  onClose,
}: {
  before: Preview;
  now: Preview;
  pair: FileVersionPair;
  active?: boolean;
  stageRef: RefObject<HTMLDivElement | null>;
  toolbar?: ReactNode;
  onClose: () => void;
}) {
  const failure = (!before.info && before.error) || (!now.info && now.error);
  return (
    <div
      ref={stageRef}
      className="file-comparison"
      role="group"
      aria-label="File comparison"
      tabIndex={0}
    >
      {toolbar && <div className="file-comparison-toolbar">{toolbar}</div>}
      {now.info && now.error && <FailureState failure={now.error} />}
      {failure ? (
        <FailureState
          failure={failure}
          onRetry={() => {
            before.retry();
            now.retry();
          }}
        />
      ) : !before.info || !now.info ? (
        <PreviewLoading />
      ) : before.file && now.file && before.info.text && now.info.text ? (
        <TextComparison
          key={`${before.file.id}/${before.file.locator}/${now.file.id}/${now.file.locator}`}
          workspace={before.workspace}
          sources={[
            {
              target: before.file.id,
              name: pair.before.filename,
              partial: before.info.text.partial,
            },
            {
              target: now.file.id,
              name: pair.now.filename,
              partial: now.info.text.partial,
            },
          ]}
          active={active}
        />
      ) : (
        <div className="file-comparison-sides">
          <PreviewSide
            label="Before"
            name={pair.before.label ?? pair.before.filename}
            preview={before}
            active={active}
            onClose={onClose}
          />
          <PreviewSide
            label="Now"
            name={pair.now.filename}
            preview={now}
            active={active}
            onClose={onClose}
          />
        </div>
      )}
    </div>
  );
}

function PreviewSide({
  label,
  name,
  preview,
  active,
  onClose,
}: {
  label: VersionSide;
  name: string;
  preview: Preview;
  active: boolean;
  onClose: () => void;
}) {
  const stage = useRef<HTMLDivElement>(null);
  return (
    <section aria-label={label} className="file-comparison-side">
      <VersionHeading label={label} name={name} />
      <PreviewStage
        preview={preview}
        stageRef={stage}
        stageTabIndex={0}
        htmlPreviewActive={active}
        onHtmlEscape={onClose}
        renaming={false}
        onReplace={undefined}
        onRestoreBackup={undefined}
        onChanged={undefined}
      />
    </section>
  );
}

function VersionHeading({
  label,
  name,
  detail,
}: {
  label: VersionSide;
  name: string;
  detail?: string;
}) {
  return (
    <h3 className="file-comparison-heading text-sm">
      <span className="font-medium">{label}</span>
      <span className="text-muted-foreground">{name}</span>
      {detail && <span className="text-muted-foreground">{detail}</span>}
    </h3>
  );
}

type TextSource = { target: string; name: string; partial: boolean };
type TextResult =
  { before: string; now: string } | { failure: FailureDescription };

function TextComparison({
  workspace,
  sources: [before, now],
  active,
}: {
  workspace: string;
  sources: [TextSource, TextSource];
  active: boolean;
}) {
  const [attempt, setAttempt] = useState(0);
  const [result, setResult] = useState<TextResult>();
  useEffect(() => {
    if (!active) return;
    let canceled = false;
    void Promise.all([
      attachments.text(workspace, before.target),
      attachments.text(workspace, now.target),
    ]).then(
      ([before, now]) => {
        if (!canceled) setResult({ before, now });
      },
      (error: unknown) => {
        if (!canceled)
          setResult({
            failure: describeFailure(error, "compare the file versions"),
          });
      },
    );
    return () => {
      canceled = true;
    };
  }, [active, workspace, before.target, now.target, attempt]);
  if (!result) return <PreviewLoading />;
  if ("failure" in result)
    return (
      <FailureState
        failure={result.failure}
        onRetry={() => {
          setResult(undefined);
          setAttempt((count) => count + 1);
        }}
      />
    );
  return <ComparedText before={before} now={now} result={result} />;
}

function ComparedText({
  before,
  now,
  result,
}: {
  before: TextSource;
  now: TextSource;
  result: Exclude<TextResult, { failure: FailureDescription }>;
}) {
  const data = useMemo(() => {
    const first = limitText(result.before);
    const second = limitText(result.now);
    const partial =
      before.partial ||
      now.partial ||
      first !== result.before ||
      second !== result.now;
    if (
      !partial &&
      /\.(csv|tsv)$/i.test(before.name) &&
      /\.(csv|tsv)$/i.test(now.name)
    ) {
      const a = parseCsv(first);
      const b = parseCsv(second);
      if (
        a &&
        b &&
        (a.rows.length + 1) * a.head.length +
          (b.rows.length + 1) * b.head.length <=
          MAX_TABLE_CELLS
      )
        return {
          kind: "table" as const,
          before: a,
          now: b,
          rows: compareRows(a, b),
        };
    }
    return {
      kind: "text" as const,
      partial,
      lines: diffLines(first, second, { literal: true }),
    };
  }, [before.name, before.partial, now.name, now.partial, result]);

  if (data.kind === "table") {
    return (
      <div className="file-comparison-sides" data-text-comparison="">
        <TableSide
          label="Before"
          name={before.name}
          table={data.before}
          rows={data.rows.before}
          headAgainst={data.now.head}
        />
        <TableSide
          label="Now"
          name={now.name}
          table={data.now}
          rows={data.rows.now}
          headAgainst={data.before.head}
        />
      </div>
    );
  }

  return (
    <>
      {data.partial && (
        <p className="file-comparison-notice text-sm text-muted-foreground">
          Comparing the end of each version.
        </p>
      )}
      <div className="file-comparison-sides" data-text-comparison="">
        {(["Before", "Now"] as const).map((label) => {
          const earlier = label === "Before";
          const Mark = earlier ? "del" : "ins";
          const lines = earlier ? data.lines.before : data.lines.after;
          return (
            <section
              key={label}
              className="file-comparison-side"
              aria-label={label}
            >
              <VersionHeading
                label={label}
                name={earlier ? before.name : now.name}
              />
              <div
                className="file-comparison-scroll q-scroll"
                role="region"
                aria-label={`${label} text`}
                tabIndex={0}
              >
                {lines.length === 0 && (
                  <p className="file-comparison-notice text-sm text-muted-foreground">
                    Empty file
                  </p>
                )}
                {lines.map((line, index) =>
                  line.kind === "same" ? (
                    <div
                      key={index}
                      className="file-comparison-same text-muted-foreground"
                    >
                      {plural(line.count, "line")} unchanged
                    </div>
                  ) : (
                    <div key={index} className="file-comparison-line font-mono">
                      {line.parts.length ? (
                        line.parts.map((part, at) =>
                          part.changed ? (
                            <Mark key={at}>{part.text}</Mark>
                          ) : (
                            part.text
                          ),
                        )
                      ) : (
                        <Mark>
                          <span className="text-muted-foreground">
                            Blank line
                          </span>
                        </Mark>
                      )}
                    </div>
                  ),
                )}
              </div>
            </section>
          );
        })}
      </div>
    </>
  );
}

type ComparedRow =
  | { kind: "same"; start: number; count: number }
  | {
      kind: "changed";
      start: number;
      cells: string[];
      against?: string[] | undefined;
    };

function compareRows(before: CsvTable, now: CsvTable) {
  const result: { before: ComparedRow[]; now: ComparedRow[] } = {
    before: [],
    now: [],
  };
  const key = (row: string[]) => JSON.stringify(row);
  let a = 0;
  let b = 0;
  for (const run of alignLines(before.rows.map(key), now.rows.map(key))) {
    if (run.kind === "same") {
      result.before.push({ kind: "same", start: a, count: run.count });
      result.now.push({ kind: "same", start: b, count: run.count });
      a += run.count;
      b += run.count;
    } else {
      run.before.forEach((_, index) => {
        const start = a + index;
        result.before.push({
          kind: "changed",
          start,
          cells: before.rows[start] ?? [],
          against: index < run.after.length ? now.rows[b + index] : undefined,
        });
      });
      run.after.forEach((_, index) => {
        const start = b + index;
        result.now.push({
          kind: "changed",
          start,
          cells: now.rows[start] ?? [],
          against:
            index < run.before.length ? before.rows[a + index] : undefined,
        });
      });
      a += run.before.length;
      b += run.after.length;
    }
  }
  return result;
}

function TableSide({
  label,
  name,
  table,
  rows,
  headAgainst,
}: {
  label: VersionSide;
  name: string;
  table: CsvTable;
  rows: ComparedRow[];
  headAgainst: string[];
}) {
  // A spreadsheet numbers the header as row 1.
  const isBefore = label === "Before";
  const Mark = isBefore ? "del" : "ins";
  return (
    <section className="file-comparison-side" aria-label={label}>
      <VersionHeading
        label={label}
        name={name}
        detail={plural(table.rows.length, "row")}
      />
      <div
        className="file-comparison-scroll q-scroll"
        role="region"
        aria-label={`${label} table`}
        tabIndex={0}
      >
        <table className="file-comparison-table" aria-label={label}>
          <thead>
            <tr>
              <th scope="col" aria-label="Row" />
              {table.head.map((cell, column) => (
                <th key={column} scope="col">
                  {cell === headAgainst[column] ? (
                    cell
                  ) : (
                    <Mark>{cell || "Blank heading"}</Mark>
                  )}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((row) =>
              row.kind === "same" ? (
                <tr key={row.start}>
                  <td
                    colSpan={table.head.length + 1}
                    className="file-comparison-same text-muted-foreground"
                  >
                    {row.count === 1
                      ? `Row ${row.start + 2} is the same`
                      : `Rows ${row.start + 2} to ${row.start + row.count + 1} are the same`}
                  </td>
                </tr>
              ) : (
                <tr
                  key={row.start}
                  data-change={isBefore ? "removed" : "added"}
                >
                  <th scope="row">{row.start + 2}</th>
                  {table.head.map((_, column) => {
                    const value = row.cells[column] ?? "";
                    return (
                      <td key={column}>
                        {value === (row.against?.[column] ?? "") ? (
                          value
                        ) : (
                          <Mark>{value || "Blank cell"}</Mark>
                        )}
                      </td>
                    );
                  })}
                </tr>
              ),
            )}
          </tbody>
        </table>
      </div>
    </section>
  );
}

export function FileCompareButton({
  onClick,
  pressed,
}: {
  onClick: React.MouseEventHandler<HTMLButtonElement>;
  pressed?: boolean;
}) {
  return (
    <Button
      variant="ghost"
      size="compact"
      onClick={onClick}
      aria-pressed={pressed}
    >
      <DesktopIcon name="Columns2" size={14} data-icon="inline-start" />
      Compare
    </Button>
  );
}
