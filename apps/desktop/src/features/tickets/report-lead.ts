/** A report's first sentence, set as its lead line, and everything after it.
 *  Null unless the report opens with a short plain statement and goes on: a
 *  question is read with what follows it. */
export function splitReportLead(
  source: string,
): { lead: string; rest: string } | null {
  const lead =
    /^(?![\s#>*+|`~<-]|\d+[.)]\s)[^\n]*?[.!?](?=[ \t]+["“]?\p{Lu}|[ \t]*\n[ \t]*\n|\s*$)/u.exec(
      source,
    )?.[0];
  // A split inside bold or code would break the markup on both sides.
  // Only a short result stands as a lead: one line, at most 45 characters, with
  // more detail after it than it says itself.
  if (
    !lead ||
    lead.replace(/\*\*|`/g, "").length > 45 ||
    /^\d|:/.test(lead) ||
    source.slice(lead.length).trim().length <= lead.length ||
    lead.endsWith("?") ||
    (lead.split("**").length - 1) % 2 ||
    lead.split("`").length % 2 === 0
  )
    return null;
  return { lead, rest: source.slice(lead.length).trim() };
}
