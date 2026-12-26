# The server and the CLI

* **Author:** trueseat
* **Date:** 2026-12-26
* **Status:** Built. The design has not had a Goldfish review.

## Decided by the owner (2026-12-26)

* The tablet app is FreeKiosk, forked with as few changes as possible: the
  server's address is not fixed, and there is no telemetry.
* The server is written in Rust, takes the place of FreeKiosk Cloud, and is
  hosted on the OpenSeat Hub.
* Agents work with the kiosks through a CLI.
* Functionality is minimal.

## Does it need a database?

It needs to remember things: which tablets belong, their keys, and changes a
tablet has not fetched yet. It does not need a database *server*. One SQLite
file, inside the program and in the directory the Hub gives a space, is
enough. The cost is that only one instance of the server can run, which is
plenty: a tablet makes one small call every 30 seconds.

## How it works

```
agent or person -> CLI -> server (Hub space, SQLite) <- FreeKiosk app
```

The tablet always calls the server, so it needs no open port and works from
any network. A change therefore takes up to 30 seconds to arrive.

| Choice | Reason |
| --- | --- |
| The tablet paths copy FreeKiosk Cloud's | The app stays close to its source and can follow its updates |
| The server keeps only changes the tablet has not confirmed | The app applies partial settings. The tablet stays the one truth, and a change made on it is not undone |
| A setting the tablet does not report, or of another type, is refused | The app would ignore it without a word, and an agent would think that it worked |
| A command is handed over once and expires after 10 minutes | Better not to reboot than to reboot twice, or a day late |
| One admin token | One group of admins is enough for now. The space is public, so the server checks callers itself |
| An unknown tablet gets 404, never 401 | 401 makes the app erase itself, so a lost database would cost every tablet |
| A removed tablet's key is kept, marked as removed | It is told to leave whenever it next calls, even after months |
| The CLI answers in JSON and waits for the tablet | An agent sees what happened, not only that it asked |
| No web page | The CLI covers it. See below |

## Not in this version

Each needs a reason before it is built:

* **App installs and updates of the app.** The app sends its key to the
  address it downloads from, so the server would have to keep the files
  itself. Until then a new version of the fork is installed by cable or from
  the app's own update screen.
* A web page for people, groups of tablets, alerts, playlists, several
  organisations, and an admin account for each person.
* An MCP server. An agent that can run a program can use the CLI.

## Open questions

| # | Question |
| --- | --- |
| Q1 | Does it work with a real tablet? Enrolling, settings, each command and screenshots must be tried |
| Q2 | Is one admin token enough, or must agents get rights of their own, for example without `execute_js`? |
| Q3 | Should the server also be packaged for Home Assistant? |
