/** A report's first sentence, set as its lead line, and everything after it.
 *  Null when the report does not open with a plain statement: a question is
 *  read with what follows it. */
export function splitReportLead(
  source: string,
): { lead: string; rest: string } | null {
  const lead =
    /^(?![\s#>*+|`~<-]|\d+[.)]\s)[^\n]*?[.!?](?=[ \t]+["“]?\p{Lu}|[ \t]*\n[ \t]*\n|\s*$)/u.exec(
      source,
    )?.[0];
  // A split inside bold or code would break the markup on both sides.
  if (
    !lead ||
    lead.endsWith("?") ||
    (lead.split("**").length - 1) % 2 ||
    lead.split("`").length % 2 === 0
  )
    return null;
  return { lead, rest: source.slice(lead.length).trim() };
}
