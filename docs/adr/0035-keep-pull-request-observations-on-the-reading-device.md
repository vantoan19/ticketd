# Keep pull request observations on the reading device

A linked pull request can be readable through one device's GitHub account and private to that account on another device. Workspace sync, backups and portable exports carry the authored Implementation evidence link. Each device verifies its own GitHub CLI account and keeps the provider's titles, lifecycle and check results in a cache beside its Workspace.

The desktop and CLI share that cache. A read uses the entry only when the current credential matches the verified account binding. GitHub CLI retains control of the credential, and the cache stores a one-way fingerprint to identify that binding. Each device can refresh a link independently, even when it imports zero GitHub issues.
