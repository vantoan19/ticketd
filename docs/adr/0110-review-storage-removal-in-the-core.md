# Review Storage removal in the core

Settings must open quickly even when a Workspace has years of worktree records and large build directories. Disk size and file safety can also change between opening Settings and removing a folder.

Use a device-local inventory query to read current owners and the last measurements. Exclude retired checkouts from the inventory. Inspect a bounded number of folders in the background, outside the Workspace write transaction. Measurements are advisory and do not authorize removal. They do not travel in a portable export or through Workspace sync.

Use the same core review for user and automated cleanup. A review identifies each folder, the files to remove, any files to keep, and what protects them. Apply reviews under the folder's exclusive usage claim and recheck the Git and filesystem state. If an item changed, keep it and continue with the other reviewed items. Worktree removal keeps the branch and uses the existing removal receipt.

Remove only directories Git ignores as a whole when trimming build files. Preserve stand-alone ignored files, and keep the checkout when any are present. An Everything review can still offer the verified build directories for those checkouts. Verify the checkout registration and scratch folder provenance. Scratch folders qualify only when a Chat records a managed child of this Workspace's scratch root. Keep the shared root for Harness discovery. Unlink links without traversing them, and refuse nested repositories and unsupported mounts.

A live scan on page load would make Settings wait on directory walks, Git and process checks. Deleting with the cached result would make stale measurements dangerous. Reading the inventory and authorizing deletion independently keeps Settings responsive without trusting old observations to remove files.
