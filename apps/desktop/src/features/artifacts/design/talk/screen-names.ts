/** Which screens an Agent's words name. */
import type { TalkScreen } from "./actions";

const escaped = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** Each title at its first place as a whole name, the longest titles first. */
export function named(text: string, screens: TalkScreen[]) {
  const found: { at: number; end: number; id: string }[] = [];
  for (const screen of [...screens].sort(
    (a, b) => b.title.length - a.title.length,
  )) {
    const match = new RegExp(
      `(?<![\\p{L}\\p{N}])${escaped(screen.title)}(?![\\p{L}\\p{N}])`,
      "u",
    ).exec(text);
    if (!match) continue;
    const end = match.index + match[0].length;
    if (found.some((other) => match.index < other.end && end > other.at))
      continue;
    found.push({ at: match.index, end, id: screen.id });
  }
  return found.sort((a, b) => a.at - b.at);
}

/** Marks that only a Markdown reader can draw. */
const MARKED = /[[\]`*_|<>]|^\s*(#|[-+] |\d+\. )/m;

/**
 * The paragraphs of an answer: a plain one that names a screen is drawn here, the
 * rest stay together for the Markdown reader.
 */
export function paragraphs(source: string, screens: TalkScreen[]) {
  const parts: { plain: boolean; text: string }[] = [];
  // Code may hold blank lines of its own, so it is not cut apart.
  const cut = source.includes("```") ? [source] : source.split(/\n\s*\n/);
  for (const text of cut) {
    const plain = !MARKED.test(text) && named(text, screens).length > 0;
    const last = parts.at(-1);
    if (!plain && last && !last.plain) last.text += `\n\n${text}`;
    else parts.push({ plain, text });
  }
  return parts;
}

const bare = (text: string) =>
  text.replace(/[*_`]/g, "").replace(/\s+/g, " ").trim();

/** Whether the last paragraph already ends with the question. */
export const saysAlready = (source: string, question: string) =>
  bare(source.split(/\n\s*\n/).at(-1) ?? "").endsWith(bare(question));
