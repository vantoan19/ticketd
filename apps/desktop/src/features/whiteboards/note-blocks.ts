/**
 * A note's Markdown as the desk draws it: its pictures on top, then one block
 * per written line. A note is short text, so a heading, a list item or a line is
 * all it shows; editing uses the app's Markdown editor.
 */
export type Run = { kind: "text" | "bold" | "link" | "code"; text: string };
export type Block = { kind: "heading" | "item" | "line"; runs: Run[] };
export type Picture = { uri: string; alt: string };

const PICTURE = /!\[((?:\\.|[^\]\\])*)\]\(([^)\s]+)\)/g;
const INLINE =
  /\*\*([^*]+)\*\*|\[([^\]]+)\]\([^)]+\)|`([^`]+)`|(https?:\/\/\S+)/g;

function runsOf(line: string): Run[] {
  const runs: Run[] = [];
  let at = 0;
  for (const match of line.matchAll(INLINE)) {
    const [whole, bold, link, code, url] = match;
    if (match.index > at)
      runs.push({ kind: "text", text: line.slice(at, match.index) });
    if (bold !== undefined) runs.push({ kind: "bold", text: bold });
    else if (link !== undefined) runs.push({ kind: "link", text: link });
    else if (code !== undefined) runs.push({ kind: "code", text: code });
    else runs.push({ kind: "link", text: url!.replace(/^https?:\/\//, "") });
    at = match.index + whole.length;
  }
  if (at < line.length) runs.push({ kind: "text", text: line.slice(at) });
  return runs;
}

export function noteBlocks(body: string): {
  pictures: Picture[];
  blocks: Block[];
} {
  const pictures: Picture[] = [];
  const text = body.replace(PICTURE, (_, alt: string, uri: string) => {
    pictures.push({ uri, alt: alt.replace(/\\(.)/g, "$1") });
    return "";
  });
  const blocks = text
    .split("\n")
    .filter((line) => line.trim())
    .map((line): Block => {
      const heading = /^#{1,3}\s+(.*)/.exec(line);
      if (heading) return { kind: "heading", runs: runsOf(heading[1]!) };
      const item = /^[-*]\s+(.*)/.exec(line);
      if (item) return { kind: "item", runs: runsOf(item[1]!) };
      // A line that is only bold reads as a heading.
      const bold = /^\*\*([^*]+)\*\*$/.exec(line.trim());
      if (bold) return { kind: "heading", runs: runsOf(bold[1]!) };
      return { kind: "line", runs: runsOf(line) };
    });
  return { pictures, blocks };
}
