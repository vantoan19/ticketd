# A worktree record outlives its folder

Removing a managed worktree can reclaim disk space while keeping every commit on its branch. A Chat needs the same path to continue its Harness session, and a Ticket or Plan needs a stable folder when another Agent takes over.

Keep the worktree's device-local identity, owner, branch and path after removal. The first Chat that used an existing worktree becomes its owner on upgrade. Additional Chats keep their links. A Ticket or Plan can own one worktree in a Workspace on a device. A Chat or delegated Agent can own more than one.

Recreate the checkout on demand at its recorded path from its existing local branch. Leave the branch and its commits in place. Refuse to proceed when the branch is gone, another checkout uses it, the repository cannot be verified, or the destination is occupied. A person can then choose how to continue. A Ticket or Plan has no such choice, so once ticketd has finished removing its checkout, its branch is checked out as it is now, and a branch that is gone is started again as on a first start. Worktree records restored into a different Workspace retain their historical links. That Workspace can only manage paths in its own worktree storage, so a Ticket or Plan started there gets a checkout and branch of its own and the other record stays as history.

Keep durable intent across filesystem and Git operations. Recovery reserves the destination without replacing an existing path. A recovery-specific Git lock identifies an interrupted registration. A restart can finish checkout without overwriting files that appeared in the folder. Worktree usage claims exclude Storage removal, recovery and starting work in an incomplete folder. The record becomes available after the linked checkout is verified.

Generating a new path or worktree record on each recovery would break Chat sessions and leave historical links pointing to the old checkout. Deleting the branch with the folder would also discard the most reliable reference to the work. The lasting record preserves those references and supports later reuse.
