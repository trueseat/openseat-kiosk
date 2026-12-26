# Research: kiosks, Android, Rust and the Hub

* **Read on:** 2026-12-26, all sources, unless a line says otherwise.
* **Method:** public documentation and source files. No kiosk app was
  installed and no device was used. Claims about a product are its maker's own.
* **Marks:** *[secondary]* means the primary source was not found.
  *[untried]* means our own technical belief that needs an experiment.

## 1. Fully Kiosk

Fully Kiosk Browser is a closed-source Android app. It shows pages in the
Android WebView and locks the device around them. It names more than 350
settings and supports Android 6 to 17 ([home][fk], [features][fk-all]).

| Area | What it does | Paid? |
| --- | --- | --- |
| Pages | Start URL, tabs, URL allowlist and blocklist, custom error page, reload on idle, error, screen on or network return | Partly |
| Lock | Kiosk mode with an exit gesture and PIN; blocks buttons, status bar, other apps | Yes |
| Screen | Keep on, brightness, sleep schedule, screensaver | Partly |
| Motion | Camera, microphone or movement wakes the screen | Yes |
| Remote Admin | A web page and REST interface **on the device**, port 2323, with a password | Yes |
| Integration | JavaScript interface, REST, MQTT, NFC, QR, Bluetooth, beacons | Partly |
| Launcher | Other apps, single-app mode | Partly |
| Fully Cloud | Groups, configurations, provisioning, alerts, commands queued for offline devices | See below |

**Price.** The licence is 8.90 EUR or 10.99 USD plus tax per device, once
([licence][fk-plus]). Remote actions, monitoring and pushing a configuration
through the cloud need a subscription of up to 1.18 EUR per device per month.
Its own example is 0.95 EUR for 100 devices paid yearly, which is 1,140 EUR a
year ([cloud][fk-emm]).

**What its documents teach us**

* Locking without provisioning is weak. Its own page says that Android 12 and
  later leave gaps, and recommends provisioning ([kiosk mode][fk-kiosk]).
* Remote Admin by default is plain HTTP on the device. HTTPS means making a
  certificate for every device by hand ([remote admin][fk-remote]).
* The cloud works behind NAT with no open port, because the device calls out
  ([cloud][fk-emm]). This is the better model for us.

## 2. Alternatives

| Product | Licence | Written in | What is worth noting |
| --- | --- | --- | --- |
| [FreeKiosk][frk] | MIT | React Native, Kotlin | The closest rival. Device owner, over 40 REST endpoints, MQTT, ADB setup, Android 8+. Its cloud is priced per device after the first. Its maker says the server will be open source in 2027. |
| [Webview Kiosk][wvk] | AGPL-3.0 | Android native | Lock task, URL filters, MQTT, settings as text. A small, stand-alone scope. |
| [WallPanel][wp] | Apache-2.0 | Android native | Home dashboards; MQTT, camera, sensors. |
| [Headwind MDM][hmdm] | Apache-2.0 community edition *[secondary]* | Java | Device management with a self-hosted server. Broader than a kiosk. |
| Android Management API | Google service | None | Google's own agent locks a device and can run a web page as the kiosk app ([dedicated devices][amapi]). Access for vendors needs Google's approval *[secondary, [Bayton][bay-allow]]*. The control server is Google's. |

**The hard question.** FreeKiosk is free, MIT licensed and already does most
of what Fully does. The gap we see today is a management server that an
organisation can host itself. That gap may close: its README says 2027, while
its roadmap says that no date is set.

**FreeKiosk can already use another server.** Its cloud settings have a server
address field, and ADB setup has `cloud_url`
([ADB configuration](https://github.com/RushB-fr/freekiosk/blob/main/docs/adb-configuration.md)).
No such server is published. The app is MIT licensed, so its source shows what
the server must answer: plain HTTP calls under `/api/v1/devices/` with a key
per device in `Authorization: Bearer`. The interface is not documented as
stable. Nothing was tried.

## 3. What Android allows

### Locking

* Real locking is *lock task mode*. Only a device policy controller can allow
  an app to use it. One app may be both ([lock task][lt]). In practice the
  kiosk app must be the **device owner**.
* Without it, *screen pinning* looks similar, but the user can leave
  ([lock task][lt]).
* A device owner can also make the app the home screen, so it starts with the
  device, and can forbid safe boot, factory reset, new users and USB storage
  ([cookbook][cook]).

### Becoming device owner

| Way | Needs | Risk |
| --- | --- | --- |
| ADB: `dpm set-device-owner` | A cable, and no accounts on the device ([FreeKiosk][frk-inst]) | Does not scale past a few devices |
| QR code in the setup wizard | A new or reset device, Android 7+ ([Fully][fk-prov]) | **Google may block it; see below** |
| Zero-touch | Devices from a reseller, Android 8+ | We did not research it |

Android 12 and later need two activities in the app for QR setup
([Android 12][a12]).

**The largest outside risk.** Google blocks any device policy controller it
has not approved during enrolment, with the message "App blocked to protect
your device" ([Google][gapprove]). A developer can appeal if the app follows
Google's rules on unwanted software. The page gives no time limit and names no
exception for open-source or in-house apps. Developers report appeals without
an answer ([thread][ae-2909], [thread][ae-1550]). One expert dates the change
to 2025 and names FreeKiosk among the kinds of app concerned
([Bayton][bay-allow]).

Google's page speaks of enrolment only. One project reports that setup by ADB
still works *[secondary]*. Devices without Google services should not be
affected *[untried]*. We found nothing on whether FreeKiosk is approved.

### Installing outside Google Play

Google starts requiring that developers verify their identity and register
their apps. It began on 30 September 2026 in four countries, for installs
from participating stores. It is to cover all apps on certified devices
worldwide in 2027 ([timeline][dv]). ADB installs are exempt. Apps from an organisation's
store on managed devices are exempt ([FAQ][dv-faq]). An account costs 25 USD,
or nothing for up to 50 devices ([help][dv-help]). So the project needs a verified
publisher before a wide release.

## 4. "Everything in Rust"

Android starts components by **class name**, and calls back through Java
classes. Rust compiles to a native library. The question is who supplies the
classes.

**Facts**

* `NativeActivity` is part of Android. An app can declare it and derive
  nothing ([reference][na]). The `android-activity` crate builds on it.
* An app with no DEX code sets `hasCode` to `false` ([manifest][hascode]).
* `DeviceAdminReceiver` is a public class, not an abstract one
  ([source][dar]).
* `WebViewClient` is a class, not an interface ([reference][wvc]). Java's
  dynamic proxies cover interfaces only. So reacting to page errors or links
  needs a real subclass, which is DEX code.
* WebView can read a URL allowlist and blocklist from the app's own managed
  settings ([policies, old version of the page][wvpol]). A device owner can
  write such settings. Google's documents disagree on whether apps that use
  WebView respect it.
* `wry`, the web view library of Tauri, puts Kotlin into the app: the three
  files we counted have 616 lines ([source][wry]).
* Servo is a web engine in Rust. It is at 0.9.0, released 2026-12-10, under
  MPL-2.0 ([crate][servo]). Other OpenSeat specifications exclude MPL parts.

**Options**

| | Option | Java or Kotlin | Where it fails |
| --- | --- | --- | --- |
| R1 | No DEX. Declare Android's own classes in the manifest; call everything through JNI. | None | No callbacks. The app must poll for page errors. The URL allowlist rests on the disputed WebView setting. *[untried]* |
| R2 | Rust, with a small set of shim classes that only forward to Rust. | A few small classes | Not "everything", and it needs the Android build tools. This is the common way. |
| R3 | As R2, but a Rust build step writes the DEX bytes. | None in source | We would own a small DEX writer. No maintained crate was found; `dex` only reads, and dates from 2021. |
| R4 | `wry` or Tauri | Hundreds of lines, not ours | Brings Gradle and AndroidX. We would still add device-owner classes. |
| R5 | Servo instead of WebView | Still needs R1 to R3 for locking | Young engine; many dashboards may not render; licence; size. |

`unsafe` is unavoidable at the JNI border. The other products forbid it in
the whole workspace. Here it would have to be confined to one crate.

## 5. The Hub as the server

Read in the Hub's documentation, repository `trueopenseat/openseat`.

| Need | What the Hub gives |
| --- | --- |
| Run a Rust server | Content type `rust`, built from `Cargo.lock`. It listens on the Unix socket in `OPENSEAT_SOCKET`. |
| Store data | `OPENSEAT_DATA_DIR` is kept across versions. SQLite fits if `max_instances = 1` (the default is 3). |
| Sign-in for administrators | The Hub signs people in and sends `X-Openseat-User` and `X-Openseat-Groups`. |
| Devices calling in | Plain requests and WebSockets work. A request may last 5 minutes by default, so a long poll fits. |

**Two problems to solve**

1. **A tablet has no user.** A private space needs a Hub token, and a token
   belongs to a person's account. A public space lets the server check its own
   device keys, if `pass_authorization = true`. But a public space also shows
   the administration page to the internet, so the server must then refuse
   anyone the Hub did not sign in. It is not confirmed that a public space
   sends the identity headers for a signed-in viewer.
2. **A tablet showing a private Hub dashboard must sign in** with nobody there
   to do it, and stay signed in. The Hub has no feature for this that we
   found. It may be the best reason for this product to exist, and it may need
   a change in the Hub.

The Hub is itself not released yet.

## 6. Experiments to run before the design is fixed

No Android device or emulator was available for this research.

| # | Question |
| --- | --- |
| E1 | Can an app with no DEX become device owner, lock itself, show a WebView inside `NativeActivity`, take touch and keyboard input, and start after a reboot? |
| E2 | Does WebView respect the URL allowlist from managed settings? |
| E3 | Does Play Protect block an unapproved device owner by QR code, and by ADB, on current Google devices? |
| E4 | What does Google's approval need, and how long does it take? |
| E5 | How can a tablet stay signed in to a private Hub space? |

[fk]: https://www.fully-kiosk.com/en/
[fk-all]: https://www.fully-kiosk.com/docs/en/features/all
[fk-plus]: https://www.fully-kiosk.com/docs/en/legal/fully-plus-license
[fk-emm]: https://www.fully-kiosk.com/docs/en/management/fully-cloud-emm
[fk-kiosk]: https://www.fully-kiosk.com/docs/en/features/kiosk-mode
[fk-remote]: https://www.fully-kiosk.com/docs/en/features/remote-admin
[fk-prov]: https://www.fully-kiosk.com/docs/en/management/device-provisioning
[frk]: https://github.com/RushB-fr/freekiosk
[frk-inst]: https://github.com/RushB-fr/freekiosk/blob/main/docs/installation.md
[wvk]: https://github.com/nktnet1/webview-kiosk
[wp]: https://github.com/thecowan/wallpanel-android
[hmdm]: https://github.com/h-mdm/hmdm-server
[amapi]: https://developers.google.com/android/management/policies/dedicated-devices
[lt]: https://developer.android.com/work/dpc/dedicated-devices/lock-task-mode
[cook]: https://developer.android.com/work/dpc/dedicated-devices/cookbook
[a12]: https://developer.android.com/work/versions/android-12
[ae-1550]: https://www.androidenterprise.community/android-enterprise-general-discussions-3/google-play-protect-s-new-policy-for-custom-dpc-1550
[ae-2909]: https://www.androidenterprise.community/android-enterprise-general-discussions-3/play-protect-blocking-custom-dpc-app-during-6-tap-qr-provisioning-appeal-submitted-2909
[bay-allow]: https://bayton.org/blog/2025/12/the-dpc-allowlist/
[gapprove]: https://support.google.com/work/android/answer/16694822
[dv]: https://developer.android.com/developer-verification
[dv-faq]: https://developer.android.com/developer-verification/guides/faq
[dv-help]: https://support.google.com/android-developer-console/answer/16561738
[na]: https://developer.android.com/reference/android/app/NativeActivity
[hascode]: https://developer.android.com/guide/topics/manifest/application-element
[dar]: https://android.googlesource.com/platform/frameworks/base/+/refs/heads/main/core/java/android/app/admin/DeviceAdminReceiver.java
[wvc]: https://developer.android.com/reference/android/webkit/WebViewClient
[wvpol]: https://chromium.googlesource.com/chromium/src.git/+/57.0.2929.1/docs/webview_policies.md
[wry]: https://github.com/tauri-apps/wry/tree/dev/src/android/kotlin
[servo]: https://crates.io/crates/servo
