# Quiet test

A stand-in for a person's other work, run beside Browser Use tests (T-AX794). It reports whatever it did not do itself.

**It takes over the keyboard, pointer, clipboard and focus. Run it only on a test computer or a hosted runner**, unlocked, with nobody using it. Needs Windows, Node and the .NET Framework that Windows includes.

```powershell
$env:TICKETD_QUIET_TEST_COMPUTER = "1"
# Show that each disturbance is caught (about two minutes).
node tests/browser/quiet/quiet.mjs --i-am-a-test-computer --self-test
# A quiet run of ten minutes.
node tests/browser/quiet/quiet.mjs --i-am-a-test-computer --seconds 600 --report out.json
# Beside another test: lasts 600 seconds, or longer if the command does.
node tests/browser/quiet/quiet.mjs --i-am-a-test-computer --seconds 600 --report out.json -- node other-test.mjs
```

`--ignore <process name>` leaves out that program's windows, flashes and focus changes. The command is started without a shell.

`--watch-only --seconds 20` only reads (windows, flashes, clipboard counter, sounds) and needs neither guard.

Delays are from sending a key, or asking to switch windows, until the desktop compositor has taken the drawn frame.
