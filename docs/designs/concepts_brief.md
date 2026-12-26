# OpenSeat Kiosk

* **Author:** trueseat
* **Date:** 2026-12-26
* **Status:** Superseded on 2026-12-26 by [the server's design](server.md). The
  owner chose to fork the FreeKiosk app and to build only the server and a
  CLI. Kept as a record.

## From the owner

* The product replaces Fully Kiosk. Other kiosks may inspire it.
* It is an Android app, with a server only if one is needed.
* Everything is to be written in Rust.
* Functionality is minimal, and the infrastructure is simple.
* If there is a server, the OpenSeat Hub hosts it.

## Overview

A small Android app turns a tablet into a locked screen for one website. An
organisation sets it up once. After that the tablet starts by itself, returns
to its page after a fault, and takes its settings from a server the
organisation runs. The app also works with no server at all.

The proposed difference from Fully Kiosk is not the number of features. It is
that both halves are open source, that there is no fee per device, and that
the organisation runs the server itself.

## Analysis

These points come from [the research](../research/kiosks-and-android.md). The
Goldfish review has not run yet and will replace or extend them.

1. **A rival already exists.** FreeKiosk is free, MIT licensed, and covers
   most of Fully. Its server is closed for now, with an open release announced
   for 2027 in one place and undated in another. Its app already accepts
   another server address. "A free Fully" is not enough of a reason to build this. "A kiosk
   that belongs with the Hub" may be.
2. **Google can stop easy setup.** A lock that holds needs the app to be
   device owner. Google blocks unapproved apps from that role during QR setup.
   Setup by cable is the fallback, and it does not suit many devices.
3. **"Everything in Rust" meets Android's class names.** An app with no Java
   at all may be possible, but nobody here has tried it, and it would get no
   callbacks from the web view. The usual way adds a few small forwarding
   classes.
4. **The unsolved part is sign-in.** A tablet on a wall must show a private
   dashboard with nobody there to sign in. If the tablets are to show Hub
   apps, this matters more than any feature in Fully's list.

## Goals vs. Non-Goals

**Proposed goals for the first version**

| # | The app… |
| --- | --- |
| G1 | shows one start page full screen, in the WebView of the device, with the screen kept on |
| G2 | locks the device as device owner, and opens its settings only by a gesture and a PIN |
| G3 | starts with the device, and reloads after an error, after the network returns, or when idle |
| G4 | keeps people on an allowlist of addresses |
| G5 | takes all its settings from one small file, loaded by cable, by QR code or from the server |
| G6 | calls out to the server to fetch settings, report its state, and fetch commands: reload, restart, screen on or off |

**Proposed server:** one Rust program with SQLite, run as a space on the Hub.
It lists the devices, holds their settings, and queues commands for those that
are offline. The device always calls the server, so no port is open on the
device and it works behind NAT.

**Proposed non-goals for the first version:** motion and face detection, MQTT,
a REST interface on the device, a JavaScript interface, a launcher for other
apps, video playlists, a screensaver, NFC, Bluetooth, beacons, printing,
installing other apps, statistics, iOS, and general device management.

## Alternatives Weighed

None has been rejected by the author yet. These are open:

* **Build only the server:** use the FreeKiosk app, which already accepts
  another server address, and write a compatible server in Rust for the Hub.
  This avoids the whole Android part. But the app stays React Native and
  Kotlin, and we would depend on an interface its maker can change.
* **Use Google's Android Management API:** no app of our own, but Google's
  service controls the devices.
* **How Rust meets Android:** options R1 to R5 in the research, section 4.
* **No server:** settings by file and QR code only.

## Open questions

| # | Question | What depends on it |
| --- | --- | --- |
| Q1 | Where will the first tablets hang, who touches them, how many are there, and which models? | How strong the lock must be; whether setup by cable is enough |
| Q2 | What do they show, and does it need a sign-in? | Whether tablet sign-in to the Hub is the core of the product |
| Q3 | Which Fully functions are in use today, and which would be missed? | The goals and non-goals above |
| Q4 | How strict is "everything in Rust"? | Options R1 to R5 |
| Q5 | What must be possible from a distance? | Whether there is a server in the first version |

## Key Decisions & Staging for Next Steps

No decision has been made. After the answers to Q1 to Q5, the hypothesis is
confirmed, seven Goldfish reviewers test it, and this brief is revised. Then
`egm-draft` writes the design. Experiments E1 to E3 of the research need a
real Android tablet, and should run before the technical plan is fixed.
