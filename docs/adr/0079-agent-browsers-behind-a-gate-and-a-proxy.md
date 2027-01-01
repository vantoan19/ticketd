# Run agent browsers behind a gate and a proxy of our own

## Context

An agent in a Chat needs a browser that the person can watch, take over and
stop. agent-browser, the driver we use, can start Chromium itself, with a
debugging port. That port and the driver's own picture stream take orders from
any program on the computer. Stop would then depend on the driver doing what it
is told, and requests blocked inside the browser still leave through sockets.

The embedded Browser of
[ADR 0053](0053-embedded-browser-engine-and-isolation.md) belongs to the
person. It keeps their sign-ins, so an agent must not drive it.

## Decision

The desktop runs a headless Chromium for each agent that asks, in a new profile
that is deleted afterwards. A new crate, `ticketd-browser-use`, owns it from the
first request to the last file. The CLI only passes the request on through the
[authenticated app channel](0078-authorize-app-commands-by-live-session.md).

ticketd starts Chromium itself and speaks to it through a pipe, so the browser
has no port. The driver gets one connection through a gate. The gate is open only
while ticketd runs a step, passes on a fixed list of commands and never takes a
second connection. The driver doesn't decide whether a step is allowed.

The driver has a port of its own. No release offers this feature until the
driver is isolated.

Every request of the page goes through a proxy that knows one site and decides
for each request whether it may change something. One call closes the gate and
the proxy. Only then are both programs ended, each as a group of its own, the
driver first.

A page may listen on a WebSocket of its own site. What it wants to say there
stays in the proxy, also on a site where agents may change anything: nobody can
tell what a message changes. We first allowed no sockets at all. Pages of
Next.js then never start in development, because their server sends a part of
the page that way.

ticketd takes the pictures and sends a person's clicks and keys itself. The
driver's stream stays off.

## Consequences

Stop doesn't wait for the page, the browser or the driver. The driver can be
replaced without touching a rule. ticketd now owns a small part of Chromium's
protocol, and each new browser version has to pass the crate's tests with the
real programs.

A site is an `http` address on this computer. A page that loads its data with
POST or over a socket stays empty while an agent may only read, and the agent is
told so. A site that changes something on a GET, or when a socket opens, isn't
stopped. A development server that waits for the page's word updates it only in
part, so agents open a page again after a change to the code. A program that runs with the
person's own rights can still read their other programs, this one included.
