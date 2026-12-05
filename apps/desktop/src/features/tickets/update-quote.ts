/** The first sentence of an update, short enough to quote in a reply. */
export function quoteOf(brief: string): string {
  const line =
    brief
      .split("\n")
      .map((text) => text.replace(/^[#>\s*-]+/, "").trim())
      .find(Boolean) ?? "";
  const sentence = /^.*?[.!?](?=\s|$)/.exec(line)?.[0] ?? line;
  const plain = sentence.replace(/\.$/, "");
  if (plain.length <= 80) return plain;
  // Cut at a word boundary so the quote never ends mid-word.
  const cut = plain.slice(0, 79);
  const space = cut.lastIndexOf(" ");
  return `${(space > 20 ? cut.slice(0, space) : cut).trimEnd()}…`;
}
