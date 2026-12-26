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
  let cell = "";
  let quoted = false;
  for (
    let index = text.startsWith("\uFEFF") ? 1 : 0;
    index < text.length;
    index++
  ) {
    const char = text[index]!;
    if (quoted) {
      if (char !== '"') cell += char;
      else if (text[index + 1] === '"') cell += text[++index]!;
      else quoted = false;
    } else if (char === '"' && cell === "") quoted = true;
    else if (char === separator) {
      record.push(cell);
      cell = "";
    } else if (char === "\n" || char === "\r") {
      if (char === "\r" && text[index + 1] === "\n") index++;
      records.push([...record, cell]);
      record = [];
      cell = "";
    } else cell += char;
  }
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
  const count = (separator: string) => header.split(separator).length - 1;
  return [",", ";", "\t"].reduce((best, next) =>
    count(next) > count(best) ? next : best,
  );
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
