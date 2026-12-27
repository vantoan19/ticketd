/** The most columns drawn as a table; a wider file stays text. */
const MAX_COLUMNS = 500;

export type CsvTable = {
  head: string[];
  /** Every record after the header. */
  rows: string[][];
};

/**
 * A comma, semicolon or tab separated file as a table (RFC 4180 quoting). The
 * separator is the one the header line uses most. Nothing to show as a table
 * (no line, or too many columns) is null.
 */
export function parseCsv(text: string): CsvTable | null {
  const separator = separatorOf(text);
  const records: string[][] = [];
  let record: string[] = [];
  // Slice whole fields so long cells don't retain a chain of per-character strings.
  let start = text.startsWith("\uFEFF") ? 1 : 0;
  let quotedPart = "";
  for (let index = start; index < text.length; index++) {
    const char = text[index]!;
    if (char === '"' && index === start) {
      let end = text.indexOf('"', start + 1);
      while (end >= 0 && text[end + 1] === '"')
        end = text.indexOf('"', end + 2);
      index = end < 0 ? text.length : end;
      quotedPart = text
        .slice(start + 1, index)
        .split('""')
        .join('"');
      start = index + 1;
      continue;
    }
    if (char !== separator && char !== "\n" && char !== "\r") continue;
    const cell = quotedPart + text.slice(start, index);
    // Every header field counts, but data rows may have trailing empty cells.
    if (record.length >= MAX_COLUMNS && cell !== "") return null;
    record.push(cell);
    if (char !== separator) {
      if (char === "\r" && text[index + 1] === "\n") index++;
      records.push(record);
      record = [];
    } else if (!records.length && record.length === MAX_COLUMNS) return null;
    start = index + 1;
    quotedPart = "";
  }
  const cell = quotedPart + text.slice(start);
  if (cell !== "" || record.length) records.push([...record, cell]);
  const [first, ...rows] = records;
  if (!first) return null;
  // As wide as the longest record, so no cell is left out; a trailing separator adds nothing.
  let width = first.length;
  for (const row of rows)
    for (let column = row.length - 1; column >= width; column--)
      if (row[column] !== "") width = column + 1;
  if (width > MAX_COLUMNS) return null;
  const head = Array.from(
    { length: width },
    (_, column) => first[column] ?? "",
  );
  return { head, rows };
}

function separatorOf(text: string) {
  const end = text.search(/[\r\n]/);
  const header = text.slice(0, end < 0 ? text.length : end);
  function count(separator: string) {
    let total = 0;
    let index = header.indexOf(separator);
    while (index >= 0) {
      total++;
      index = header.indexOf(separator, index + 1);
    }
    return total;
  }
  const commas = count(",");
  const semicolons = count(";");
  const tabs = count("\t");
  if (commas >= semicolons && commas >= tabs) return ",";
  return semicolons >= tabs ? ";" : "\t";
}

/**
 * A column lines up on the right when its first values are all numbers, with or
 * without a currency sign or percent. Empty cells say nothing either way.
 */
export function numericColumns({ head, rows }: CsvTable) {
  const sample = rows.slice(0, 20);
  return head.map((_, column) => {
    const values = sample.map((row) => row[column] ?? "").filter(Boolean);
    return (
      values.length > 0 &&
      values.every((value) =>
        /^\(?[+−-]?\p{Sc}?[+−-]?[\d.,]+%?( ?\p{Sc})?\)?$/u.test(value),
      )
    );
  });
}
