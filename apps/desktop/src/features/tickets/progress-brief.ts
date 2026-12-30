import { decodeEntities } from "@/lib/plain-text";

const ESCAPED_PUNCT = /\\([!-/:-@[-`{-~])/g;
const INLINE_LINK = /!?\[([^\]]*)\]\((?:<[^>]*>|[^()]|\([^)]*\))*\)/g;
const REF_LINK = /!?\[([^\]]*)\]\[[^\]]*\]/g;
const AUTOLINK = /<(https?:\/\/[^>\s]+|[^\s<>@]+@[^\s<>@]+\.[^\s<>@]+)>/g;
const HTML_COMMENT = /<!--[\s\S]*?-->/g;
const HTML_TAG = /<\/?[A-Za-z][A-Za-z0-9-]*(?:\s[^<>]*)?\/?>/g;
const STAR_EMPHASIS = /(?<!\*)\*{1,3}(?=\S)([\s\S]*?\S|\S)\*{1,3}(?!\*)/g;
const UNDERSCORE_EMPHASIS = /(?<!\w)_{1,3}(?=\S)([\s\S]*?\S|\S)_{1,3}(?!\w)/g;

function stripInline(text: string): string {
  const saved: string[] = [];
  const hold = (value: string) => {
    const index = saved.length;
    saved.push(value);
    return `\uE000${index}\uE000`;
  };

  // Preserve inline code spans verbatim (no escape/entity/emphasis decoding).
  let out = text.replace(
    /(`+)([\s\S]*?)\1/g,
    (_match, _ticks, body: string) => {
      const normalized =
        body.length >= 2 &&
        body.startsWith(" ") &&
        body.endsWith(" ") &&
        /[^ ]/.test(body)
          ? body.slice(1, -1)
          : body;
      return hold(normalized);
    },
  );

  out = out
    .replace(HTML_COMMENT, " ")
    .replace(AUTOLINK, "$1")
    .replace(HTML_TAG, " ")
    .replace(/\\$/gm, " ")
    .replace(ESCAPED_PUNCT, (_match, ch: string) => hold(ch));

  for (let pass = 0; pass < 4; pass += 1) {
    const next = out.replace(INLINE_LINK, "$1").replace(REF_LINK, "$1");
    if (next === out) break;
    out = next;
  }

  for (let pass = 0; pass < 2; pass += 1) {
    out = out.replace(STAR_EMPHASIS, "$1").replace(UNDERSCORE_EMPHASIS, "$1");
  }

  out = decodeEntities(out);
  return out.replace(/\uE000(\d+)\uE000/g, (_match, index: string) => {
    return saved[Number(index)] ?? "";
  });
}

function stripBlockPrefix(line: string): string {
  let current = line;
  while (/^\s{0,3}>\s?/.test(current)) {
    current = current.replace(/^\s{0,3}>\s?/, "");
  }
  const heading = /^\s{0,3}#{1,6}(?:\s+(.*?))?(?:\s+#+\s*)?$/.exec(current);
  if (heading) return heading[1] ?? "";
  return current.replace(/^\s*(?:[-+*]|\d{1,9}[.)])(?:\s+|$)/, "");
}

/** A brief can contain Markdown; a compact row names its readable content. */
export function progressBrief(markdown: string): string {
  if (!markdown) return "";
  const lines = markdown.replace(/\r\n?/g, "\n").split("\n");
  const parts: string[] = [];
  let fence: { char: string; length: number } | null = null;
  let inParagraph = false;

  for (const rawLine of lines) {
    if (fence) {
      const close = new RegExp(`^\\s{0,3}${fence.char}{${fence.length},}\\s*$`);
      if (close.test(rawLine)) {
        fence = null;
      } else {
        parts.push(rawLine);
      }
      continue;
    }

    if (/^\s*$/.test(rawLine)) {
      inParagraph = false;
      continue;
    }

    const fenceRun = /^\s{0,3}(`{3,}|~{3,})/.exec(rawLine)?.[1];
    if (fenceRun) {
      fence = { char: fenceRun.charAt(0), length: fenceRun.length };
      inParagraph = false;
      continue;
    }

    // Indented code block (only outside an active paragraph).
    if (!inParagraph && /^(?: {4}|\t)/.test(rawLine)) {
      parts.push(rawLine.replace(/^(?: {4}|\t)/, ""));
      continue;
    }

    // Setext heading underline after paragraph text, thematic break, or link definition.
    if (
      (inParagraph && /^\s{0,3}(?:=+|-+)\s*$/.test(rawLine)) ||
      /^\s{0,3}(?:(?:\*\s*){3,}|(?:-\s*){3,}|(?:_\s*){3,})$/.test(rawLine) ||
      /^\s{0,3}\[[^\]]+\]:\s*\S/.test(rawLine)
    ) {
      inParagraph = false;
      continue;
    }

    const stripped = stripBlockPrefix(rawLine);
    const plain = stripInline(stripped);
    if (plain) parts.push(plain);
    inParagraph = !/^\s{0,3}#{1,6}(?:\s|$)/.test(rawLine);
  }

  return parts.join(" ").replace(/\s+/g, " ").trim();
}
