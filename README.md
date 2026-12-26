# OpenSeat Kiosk

Manage Android tablets that show a web page: which page, which settings, and
what each tablet is doing now.

*   **On the tablet:** a [fork of FreeKiosk](https://github.com/trueseat/freekiosk),
    an open-source kiosk app.
*   **The server** (this repository, Rust): takes the place of FreeKiosk
    Cloud. It is one program with one SQLite file, and needs no database
    server. It is made to run on an OpenSeat Hub and runs anywhere else too.
*   **The CLI** (this repository, Rust): how agents and people use the
    server. JSON answers, clear exit codes, and a built-in guide.

**Status: first version. Tested with the app's own code and simulated
tablets, not yet on a real tablet.**

## Try it on one machine

```sh
cargo build --release
export KIOSK_ADMIN_TOKEN=$(openssl rand -hex 32)
KIOSK_LISTEN=0.0.0.0:8080 target/release/openseat-kiosk-server &

export KIOSK_SERVER=http://<this machine's address>:8080
printf 2468 | target/release/openseat-kiosk token create --name lobby \
  --url https://example.com --pin-stdin --qr
```

Scan the code in the app under Settings, Advanced, Cloud. Then:

```sh
openseat-kiosk device list
openseat-kiosk config set lobby general.url=https://example.com/menu
openseat-kiosk run lobby reload
openseat-kiosk screenshot lobby --output lobby.png
```

Plain `http` is for a trial on a network you trust: keys and PINs travel in
the clear. Use the Hub, or a proxy with `https`, for anything else.

## What to read

| Read | For |
| --- | --- |
| [Running it on a Hub](docs/deploy.md) | Deployment, backup, and one danger to know about |
| [Guide for agents](docs/agent-guide.md) | The CLI. The same text as `openseat-kiosk guide` |
| [Design](docs/designs/server.md) | What was decided and why |
| [Tablet protocol](docs/tablet-protocol.md) | What the app and the server say to each other |
| [Research](docs/research/kiosks-and-android.md) | Fully Kiosk, the alternatives, and Android |

## Tests

`cargo test` runs the real server and the real CLI with a tablet that sends
what the app sends.

Apache-2.0. The app is a separate program under the MIT licence.
