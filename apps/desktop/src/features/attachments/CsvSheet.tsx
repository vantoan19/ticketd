import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Tooltip } from "@/components/ui/tooltip";
import { numericColumns, type CsvTable } from "./csv-table";
import { ViewBar } from "./ViewBar";

/** Rows drawn at a time; the next ones come when the person gets there. */
const PAGE_ROWS = 100;
/** A longer cell is cut, and says itself in full on hover. */
const LONG_CELL = 26;

/** A CSV file as a table: the header, row numbers and first column stay in view. */
export function CsvSheet({
  name,
  table,
  views,
}: {
  name: string;
  table: CsvTable;
  /** The bar's Table and Text choice. */
  views: ReactNode;
}) {
  const [drawn, setDrawn] = useState(PAGE_ROWS);
  const scroller = useRef<HTMLDivElement>(null);
  const numeric = useMemo(() => numericColumns(table), [table]);
  const { head, rows } = table;
  useEffect(() => {
    const box = scroller.current;
    if (!box) return;
    const more = () => {
      if (box.scrollTop + box.clientHeight * 2 >= box.scrollHeight)
        setDrawn((count) => Math.min(rows.length, count + PAGE_ROWS));
    };
    box.addEventListener("scroll", more, { passive: true });
    return () => box.removeEventListener("scroll", more);
  }, [rows.length]);
  return (
    <>
      <div
        ref={scroller}
        className="attachment-sheet q-scroll"
        role="region"
        tabIndex={0}
        aria-label={`Table of ${name}, ${rows.length.toLocaleString()} rows and ${head.length} columns`}
      >
        <table>
          <thead>
            <tr>
              <th aria-label="Row" />
              {head.map((cell, column) => (
                <th key={column} data-num={numeric[column] || undefined}>
                  {cell}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.slice(0, drawn).map((row, index) => (
              <tr key={index}>
                {/* The header is the file's first row. */}
                <th scope="row">{index + 2}</th>
                {head.map((_, column) => {
                  const cell = row[column] ?? "";
                  return (
                    <td key={column} data-num={numeric[column] || undefined}>
                      {cell.length > LONG_CELL ? (
                        <Tooltip content={cell}>
                          <span className="attachment-sheet-cut">{cell}</span>
                        </Tooltip>
                      ) : (
                        cell
                      )}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <ViewBar label="Table">{views}</ViewBar>
    </>
  );
}
