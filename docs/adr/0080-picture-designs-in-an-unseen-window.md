# Take pictures of Design screens in a window nobody sees

A person recognizes a Design by its first screen, a canvas of many screens cannot run
them all, and an Agent has to look at what it made. All three need still pictures of
screens nobody has open.

The desktop draws them in a window of its own, one web engine view per window, from
the same isolated preview as the viewer (ADRs [0052](0052-fence-live-zip-preview-delivery.md)
and [0066](0066-design-destinations-and-version-previews.md)): no network, no other
address, and no capability, so no command of ticketd is reachable. The preview server
lets only this window's own sessions load a page as its document.

The system must count the window as visible, or its pages never draw. On macOS it is
fully transparent, on the screen, above other windows, lets the mouse through, is on
every Space and is not hidden with ticketd. A hidden or off-screen window answers a
snapshot request without an error although its page never drew, so it is not used. On
Windows it stands off the screen with occlusion detection off. Neither ever takes the
focus. It is closed after a few idle seconds, and a second view opens when many pictures
wait behind a slow page or a visible screen waits behind slow background work.

A picture is kept only after the page itself reports that it loaded, decoded its fonts
and images and rendered two animation frames. A window the system does not draw gets no
frames, so a locked screen or anything untested ends in no picture, never a wrong one.
A refused picture is asked for again later.

Pictures are a cache on this computer, by version, screen, viewport, width and theme,
500 MB at most, dropping what was used longest ago. They are never synced, backed up or
exported. Removing a File or releasing a version deletes them at once; a picture is
written only under the writer lock that removal takes, after checking the preview's
authorization again, so one that finishes late is refused. Linux has no pictures and
shows the Design's mark.

## Considered options

- A second, hidden or off-screen window without the transparency: cheaper to reason
  about, but the pages do not draw.
- Screen capture: needs Screen Recording permission and shows whatever covers the page.
- A headless browser shipped with ticketd: a large dependency, and a different engine
  from the one that shows the Design.
- A private WebKit switch that lets an off-screen window draw: it worked in a trial and
  was not taken, since public functions are enough.

## Amendment, 1 January 2027: an Agent looks through the same window

`ticketd design look` asks for pictures of chosen screens, of a version or of unfinished
work. They are drawn by the same windows, behind everything a person waits for and by
never more than one of the two, so that many screens of an Agent keep no canvas
waiting. A picture for an Agent goes into its scratchpad and never into the store. It
is written under the same lock and after the same check as a kept one, so a File removed
while it is drawn leaves none.

The drawn page is also asked what is wrong with it: blank, a script error, a file it
did not get, text or width cut off. That answer comes from a page nobody trusts, so it
has a fixed shape, is cut to length and is passed on as plain text. The preview server
of this window adds the files it was asked for and does not have.

## Amendment, 1 January 2027: what a page may do, and when a picture is kept

The unseen window refuses every permission a page asks for, on every system, and its
top document goes nowhere but to its own origin and `about:blank`. Its pages have no
WebRTC, which the network rule of the preview does not cover.

Each picture starts with no cookie and nothing stored: the preview server says so with
`Clear-Site-Data` when it answers the first document of a drawing, which WebKit honors.
Only a document answered with 200 is pictured, and one that lacked a File not yet
arrived on this computer is not kept. A window that missed a picture is closed, and a
page that gave no answer twice is not drawn again until its version changes or ticketd
restarts. The canvas does not run such a page by itself either.

A page that reloads itself or sets out for a website twice is not drawn again either.
The window of any page that did not draw ends its process, since the next window for the
same address would be given it.

On macOS closing the window does not stop such a page: WebKit keeps its process running
while a question to it is unanswered. Such a window therefore ends the process with a private WebKit call, made only if the view answers to it; there is no
public one.

A File removed from a Design clears the pictures of the versions that held it, and the
rest of the Design is drawn again. The name of a kept picture also carries which Files
were removed, so one taken before a removal nobody announced here is never served.

## Amendment, 1 January 2027: what is true of every picture

A picture is kept, or handed to an Agent, only when the preview server answered the
page's document with 200 and the picture has the pixels asked for. A window draws the
pages of one Design and is closed after a picture it missed. Nothing is counted against
a screen before its own page was asked for: a window the page before will not leave is
closed and the screen is tried once more in a new one.

On Windows the open windows share one private profile, so each window clears it as it
opens, and the theme is emulated through the DevTools protocol, since the profile's
color scheme never reached these pages.

The script that removes WebRTC does not reach a `srcdoc` frame asked at once on macOS,
so the unseen window also turns WebRTC off in the engine, with a private WebKit setting
used only if the engine answers to it. Live pages keep what they had: a frame that a
Design's page makes in the viewer can still reach WebRTC.

## Amendment, 1 January 2027: pictures ahead, and of work not saved

While ticketd runs, the screens of a Design's new current version are drawn ahead: at
the smallest width, in the theme shown, behind everything else, in one window, for the
three Designs that changed last at most.

A screen an Agent wrote and has not saved is drawn from what it handed over, read
through the same check `design look` makes. That picture is held in memory only and is
drawn again when the screen's own Files change. At most four pages run in the overview;
the other screens show pictures.
