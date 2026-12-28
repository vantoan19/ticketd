/** `text` cut where `needle` (lower case) occurs: [part, whether it is the needle]. */
export function pieces(text: string, needle: string): [string, boolean][] {
  if (!needle) return [[text, false]];
  const lower = text.toLowerCase();
  const out: [string, boolean][] = [];
  let at = 0;
  for (
    let hit = lower.indexOf(needle);
    hit >= 0;
    hit = lower.indexOf(needle, at)
  ) {
    if (hit > at) out.push([text.slice(at, hit), false]);
    at = hit + needle.length;
    out.push([text.slice(hit, at), true]);
  }
  if (at < text.length) out.push([text.slice(at), false]);
  return out;
}
