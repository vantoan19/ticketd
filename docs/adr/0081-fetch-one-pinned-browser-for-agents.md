# Fetch one pinned browser for agents when it is turned on

## Context

An agent's browser needs two programs: the driver and Chromium's headless
shell. Together they are a download of 143 MB and 331 MB on disk, more than
twice the size of ticketd's own installer. Most people never use them. A Chrome
or Edge that is already installed has the person's profile, their company's
rules and a version that changes by itself, and it opens windows.

## Decision

Each release names one driver and one browser build, down to the hash of every
file. ticketd fetches both from their makers when the person turns the feature
on in Settings. Nothing that an agent asks starts a download.

ticketd checks every file after a download and again after any change to one,
and it refuses to start when a file is missing, changed or added. It never looks
for another browser. A release that names a new pair replaces both programs
together and removes the old ones. ticketd doesn't go back to an earlier pair
([ADR 0019](0019-in-app-updates-and-the-bundled-cli.md)): a bad one is fixed by
a new release.

## Consequences

The installer keeps its size. The first use needs the internet, and the
download takes about half a minute on a fast line. npm and Google see that a
computer fetched a file. There is no mirror for a company that blocks them.

A security fix in Chromium reaches people only through a ticketd release, so
someone has to follow Chromium's stable releases. The steps are in
[Releasing](../operations/releasing.md#security-releases-of-the-agent-browser).
