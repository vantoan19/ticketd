/** The label omits ticketd's prefix. Use the full branch when referring to Git. */
export function worktreeName(branch: string) {
  return branch.replace(/^ticketd\//, "") || branch;
}
