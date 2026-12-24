/** The words around the first match in plain text, or "" when there is none.
 * A match far in starts 31 characters before it, so it stays in view; CSS cuts
 * the end with an ellipsis. */
export function matchingPassage(text: string, query: string) {
  const index = text.toLowerCase().indexOf(query.trim().toLowerCase());
  if (index < 0) return "";
  return index > 48
    ? `…${text.slice(index - 31, index + 200)}`
    : text.slice(0, 200);
}
