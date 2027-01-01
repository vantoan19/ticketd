# Bind an Artifact revision to the request that authorized it

A person can ask for advice about a Design, open another Design and receive a reply while someone else saves a revision. The open viewer, the last message and the author of the latest save can each point to a different outcome. The [Editing agent](../../GLOSSARY.md) is attribution. Even a message with the user role can come from a generated review handoff.

One deliberate local request authorizes one linked outcome from the designated Agent for a particular Artifact and starting version. Keep the reviewed version and the source discussion identifiable even if the person later chooses a newer starting version. Finding an Artifact, forwarding feedback or consulting another Agent conveys no such authority. Ordinary Chat and CLI saves remain independent of saved Agent profiles.

The shared core validates the live request, the designated attempt and the starting version when committing a discussion result. Record the exact version or an unchanged outcome with the source link and the request's completion in one transaction. Recover the recorded result on retry. A successful Turn and a [replayed Chat observation](0046-retain-accepted-chat-observations.md) alone cannot establish that the save happened.

## Consequences

- The normal path needs no second confirmation. Existing Harness permissions and approval prompts still apply. An advising Agent keeps its own tools. An independent save cannot fulfill the request.
- If current advances, preserve the draft for a fresh choice. Applying the feedback to current and keeping a separate alternative have different consequences for the original history.
- If cancellation commits first, the attempt can no longer publish. If the save commits first, its result remains discoverable even when the reply is lost.
- Visible outcomes can travel with a discussion. Execution authority stays local. Reopening a synced discussion cannot restart a request.

## Amendment, 2026-12-31: a Design is saved through the live session

`ticketd design open` and `ticketd design save` reach the running desktop over the app channel. The session that asks is the one the desktop gave the Chat, so no Chat ID, saved credential or second connection carries permission, and a Personal Agent is not needed.

One rule in the core says who may save: the caller's Chat was sent a request from this Design, in the turn that is running now, and the request was addressed to the agent that asks. A follow-up that joins the turn keeps the permission. A later turn, another Chat, an adviser, an unattended run, a Chat in Trash and any command from a session that Stop ended have none. The core checks the rule again inside the transaction that writes the version, together with the starting version. Every unanswered request of that turn is linked to the one result.

When current has advanced, nothing is published: the work is kept as an [unfinished version](0062-artifact-attempts.md) and the request waits for the person, who saves it again or discards it. A repeated command with the same request ID returns the recorded result.

A caller without permission may look. It gets the files to read, and nothing is started or woken for it.

## Amendment, 2027-01-01: words typed on the canvas are permission

The amendment above says a Personal Agent is not needed, and the decision above it authorizes "one linked outcome from the designated Agent". A request from a Design needs neither a saved Agent nor a designated one: whoever answers in the Chat that got it, a harness with or without a Personal Agent, may save. What the person sends from the canvas is the permission for that turn. That covers the words typed there and the answers to its questions, as well as comments. Words typed in a Chat that no Design sent still carry none.

A turn that answers words typed on the canvas may save more than once; each save after the first starts from the version this answer saved. A version someone else saved still leads to the person's choice.

**Amendment (1 January 2027).** In Codex and Claude Code the Design commands now run through a tool that asks nothing ([ADR 0081](0081-run-design-commands-through-a-tool-that-asks-nothing.md)). Who may save is unchanged, and everything else still follows the Harness permissions.

## Amendment, 1 January 2027: which version a request starts from

The decision above binds a request to the version the person looked at. A request queued behind another one from the same Chat then always met the version that other one had saved, and asked the person to decide about their own Agent's work.

A turn for a request from a Design now starts from the newest version when every version after the one the person looked at, as the Workspace held them when the turn began, was saved by this same Chat in answer to requests of this person. Anything else among them, a save by the person's own hands, a restored version, another Chat, a command-line save or a version from another computer, leaves the turn on the version looked at, and its save meets the person's choice as before. What somebody else saves while the turn runs does not move the start either. The record keeps the version looked at; only the work moves. The older one-comment request (`agent_requests`) keeps its starting version.

