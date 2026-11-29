import { SearchHighlight } from "@/components/ui/search-highlight";

/** The words of a search query, as the core reads them: split on whitespace. */
export function queryWords(query: string) {
  return [...new Set(query.trim().split(/\s+/).filter(Boolean))];
}

/** Whether every word of the query is in the text, ignoring case: a "title match". */
export function matchesTitle(heading: string, query: string) {
  const words = queryWords(query);
  const lower = heading.toLowerCase();
  return (
    words.length > 0 &&
    words.every((word) => lower.includes(word.toLowerCase()))
  );
}

/** Documents search matches by word, including in a body excerpt. */
export function highlight(text: string, query: string) {
  return <SearchHighlight text={text} terms={queryWords(query)} />;
}
