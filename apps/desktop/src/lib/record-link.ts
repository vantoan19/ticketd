/** The Markdown link to a record a graph draws: `[T-UB1](ticketd://ticket/T-UB1)`. */
export function graphMarkdownLink(
  kind: "ticket" | "plan" | "document",
  id: string,
  label: string,
) {
  return `[${label.replace(/([[\]])/g, "\\$1")}](ticketd://${kind}/${id})`;
}
