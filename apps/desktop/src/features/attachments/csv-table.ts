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
  const [head, ...rows] = records;
  if (!head || head.length > MAX_COLUMNS) return null;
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

/** A column lines up on the right when its first cells are all numbers. */
export function numericColumns({ head, rows }: CsvTable) {
  const sample = rows.slice(0, 20);
  return head.map(
    (_, column) =>
      sample.length > 0 &&
      sample.every((row) => /^[+−-]?[\d.,]+%?$/.test(row[column] ?? "")),
  );
}
