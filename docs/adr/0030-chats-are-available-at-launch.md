# Chats are available at launch

The experimental switch gated Chat navigation, harness readiness checks and
Automation execution. Chats are now part of the desktop from launch. The
desktop observes Chat changes as soon as the Workspace opens, and Automation
execution follows each Automation's device-level switch. On upgrade, an
Automation already switched on can run even if the device previously opted
out of Chats.

This supersedes the Chat-off assumptions in [ADR 0022](0022-harnesses-plug-into-ticketds-chat-vocabulary.md)
and [ADR 0025](0025-antigravity-uses-acp-for-person-driven-chats.md).
The catalog still describes harnesses without probing an installation.
