# Find Antigravity through the login shell

On macOS, a desktop launch can omit Homebrew from the app's PATH. Search for
the first executable `agy` on the login shell's PATH on Unix, then the app's
launch PATH, then the default user installation directory. On macOS, also
check `/opt/homebrew/bin` and `/usr/local/bin` after the user directory.

The login shell's copy takes precedence when multiple copies are available.
This supersedes the executable search in
[ADR 0025](0025-antigravity-uses-acp-for-person-driven-chats.md).
