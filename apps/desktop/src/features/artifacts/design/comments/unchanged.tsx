/** What an Agent said to a request that led to no new version. */

/** As much as two lines of the field hold beside what follows it. */
const LONGEST = 110;

function firstSentence(said: string) {
  // The first line only, without the marks of Markdown.
  const line = said
    .replace(/\*\*|`/g, "")
    .trim()
    .replace(/\n[\s\S]*/, "");
  const sentence = /^.*?[.!?](?=\s|$)/.exec(line)?.[0] ?? line;
  if (sentence.length > LONGEST)
    return `${sentence.slice(0, LONGEST).replace(/\s+\S*$/, "")}…`;
  return !sentence || /[.!?…:]$/.test(sentence) ? sentence : `${sentence}.`;
}

/** The first thing said, and that nothing was saved, which is never cut. */
export function Unchanged({ said }: { said: string | null }) {
  const first = firstSentence(said ?? "");
  return <>{first && `${first} `}No new version was saved.</>;
}
