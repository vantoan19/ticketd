# Browsers that agents drive

An agent in a Chat can open a temporary, headless Chromium that the person watches in a tab beside the Chat. `crates/ticketd-browser-use` owns it from the first request to the last file. The crate knows neither the window nor the Chat. Read [ADR 0079](../adr/0079-agent-browsers-behind-a-gate-and-a-proxy.md), [ADR 0080](../adr/0080-agent-browsers-belong-to-a-persons-turn.md) and [ADR 0081](../adr/0081-fetch-one-pinned-browser-for-agents.md) before changing it.

It runs on Windows only. Agents can open, read, wait, take pictures and close; clicking and typing are the person's. A release build doesn't offer it yet. Once it does, it will offer it only in the Harnesses listed in `ticketd_core::browser_use`: the agent apps that passed their trials. The list is empty until then, and a development build offers it in every Harness.

`ticketd browser keep` makes Files of pictures only after the person said yes to it in the Chat; the job remembers each picture's SHA-256, and the desktop saves the Files itself. Everything else that makes a File of a path refuses such a picture (`browser_use::refuse_picture` in the core). A new way in has to ask it too.

## From the command to the page

```mermaid
flowchart LR
    agent[Agent] -->|ticketd browser| channel[App channel]
    channel -->|CallerAdmission| part[Desktop: browser_use.rs]
    part --> jobs[jobs.rs: who may, how many, answers]
    pane[Tab beside the Chat] <-->|pictures, control, input| part
    jobs --> job[job.rs: one browser]
    job -->|steps| driver[agent-browser]
    driver -->|one WebSocket| gate[gate.rs]
    job --> page[page.rs: ticketd's own look]
    gate --> line[line.rs: pipe]
    page --> line
    line --> chromium[Chromium]
    chromium -->|every request| proxy[proxy.rs]
    proxy --> site[The allowed site]
```

- **`jobs.rs`** is the interface of the crate (`BrowserJobs`). It checks the right to act, asks the person about a site, lets two browsers run at once and queues a third for 30 seconds, and keeps the last answers for `ticketd browser result`.
- **`job.rs`** is one browser. One task does all that takes time, step after step. Stop, a pause and a takeover don't wait for that task: they close the ways to the page on the caller's thread.
- **`holding.rs`** says who holds the page. Each change gets a new number. Input and steps carry the number they were meant for, so a late one is refused.
- **`gate.rs`** and **`proxy.rs`** are the only two ways in and out. Neither trusts the driver or the page.
- **`page.rs`** is ticketd's own line to the page: address, title, pictures, dialogs, the person's input, and the values that nobody may read.
- **`outline.rs`** and **`secrets.rs`** turn the driver's snapshot into the short answer an agent reads. A value that looks like a secret is hidden there, in the address and in the title.
- **`picture.rs`** makes the picture an agent gets when the person allowed that. ticketd takes it, not the driver, and blacks out in the pixels what the reading would hide. When it can't tell where that is, there is no picture. Secrets inside an image or a canvas aren't recognized.
- **`install.rs`** and **`programs.rs`** fetch and check the pinned pair.

The desktop part (`apps/desktop/src-tauri/src/browser_use.rs`) joins the crate to the app channel, the window and Settings. The tab lives in `apps/desktop/src/features/tabs/browser/agent/`.

## Rules to keep

- **Lock order:** the right to act (`Permit::run`), then the job's state, then the registry. Never ask for the right while holding the state.
- **A page's words go with the browser.** An answer keeps ticketd's words and the page's apart, so that the page's can be dropped when the browser ends or the person takes over.
- **Nothing is retried that may have changed something.** An unclear step is reported as unclear.
- **A site is found by its program, not its name.** Before each step ticketd checks that the same process still answers on the port and names the same build. While it answers with an error instead, only a new `open` goes on, without a word about the build: a site that broke has to be seen.
- **Every profile is prepared first.** Chromium tests the Windows password with an empty one when a profile is new, and that can lock the person's account. `folder.rs` writes the values that stop it. Never start Chromium another way.

## What Chromium and the driver do

These cost time to find out. Check them again with each new pair.

- While a page's next address hasn't answered, Chromium holds back every command to that page. Commands to the browser itself still work.
- Chromium answers `Page.navigate` before the new page is there. Its `loaderId` comes again in `Page.frameNavigated` when the page arrives, and is missing when only the part after `#` changes. `page.rs` tells the page before from the next one by it.
- Once the next page begins to arrive, Chromium refuses every answer to a dialog of the page before. That dialog then keeps the next page away, and the tab hangs for good. So `proxy.rs` holds the next page back while a dialog is open, and a refused answer ends the browser. A next page that needs no request, such as a `blob:`, can't be held back, so there the browser ends.
- Chromium shows its own copy of a file as long as that counts as fresh, which it also guesses where the site says nothing. An agent that changed the file would see the old one. So `proxy.rs` has it ask the site again for everything that isn't marked `immutable`, and never by `If-Modified-Since`: sites compare that in whole seconds and call a file unchanged when an older copy was put back.
- Chromium loads nothing for an address with a part after `#` while that page is open, also when it is the very same address. So `job.rs` opens an empty page before such an address.
- An empty page counts as no page, there and in a fresh browser. It is never told as open. A takeover or a pause stops a page that is still on its way. Where only an empty page is there it loads on, or the person would hold a white page. In a fresh browser Chromium names the address that was asked for also after the load was stopped.
- The headless shell has a clipboard of its own, ignores links that open another app, cancels file dialogs and never grants a permission.
- Chromium tells of a refused download (`Browser.downloadWillBegin`, also with `deny`), a new window (`Page.windowOpen`) and a link, script or frame to another app (`Page.frameRequestedNavigation`). It tells nothing of a redirect to another app: opening such an address only fails with `net::ERR_ABORTED`.
- Chromium sends a request again by itself when a kept-open connection closes without an answer. The proxy answers the page instead.
- Chromium asks the proxy for a tunnel (`CONNECT`) for every socket, also an unencrypted one. The proxy speaks HTTP and WebSocket inside that tunnel, so it sees the handshake and each message.
- Development servers need that socket. A page of Next.js doesn't start without it, and `next dev` refuses it when the page was opened at `127.0.0.1` and the server was started without that name.
- The driver has a port of its own. Isolation is required before release ([ADR 0079](../adr/0079-agent-browsers-behind-a-gate-and-a-proxy.md)).
- agent-browser's background program outlives the command that started it. It writes warnings to a pipe that nobody reads any more, and then loses the answer to the step it is running.
- agent-browser refuses every step while it believes that a dialog is open. ticketd answers dialogs itself, so the gate never tells the driver of one.

## Trying it

- `TICKETD_BROWSER_USE_PROGRAMS` offers the feature in a debug build. It names a folder that holds the pair, or is `fetch` to download it as a release will.
- `cargo test -p ticketd-browser-use --test '*' -- --include-ignored` needs the variable with a folder. The tests that start a browser are ignored otherwise, also in CI, so run them before a change here is handed over. On a busy computer add `--test-threads=2`.
- `TICKETD_BROWSER_USE_UNWATCHED=1` keeps browsers open while Windows is locked. Debug builds only.
- `node tests/browser/practice-site.mjs --build 81` serves a site with every case that the tests use.
