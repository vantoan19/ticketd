/** What a Send does with edits by hand that are not saved yet, said on its button. */
export function savesFirst(changes: number, atWork: boolean) {
  // While an Agent works the edits stay in the draft and go on top of its version.
  if (!changes || atWork) return undefined;
  return changes === 1
    ? "Saves your change first"
    : `Saves your ${changes} changes first`;
}
