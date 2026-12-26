# Running the server on a Hub

The repository is a Hub bundle as it is: [`openseat.toml`](../openseat.toml)
names the program, and the Hub builds it from `Cargo.lock`.

1.  Make an admin token and keep it safe: `openssl rand -hex 32`
2.  Run `openseat deploy` in the repository. The Hub builds the program and
    makes the space, but the start fails: the server refuses to run without
    the token. This is expected.
3.  Set the token, which is asked for without echo:
    `openseat secrets set KIOSK_ADMIN_TOKEN`
4.  Run `openseat deploy` again.
5.  Check that `https://kiosk.<content domain>/` answers with the server's
    name. Use this address as `KIOSK_SERVER`.

Tried on 2026-12-26 on a Hub with the testing (`process`) backend: the build,
the token, a tablet's calls, and a second deployment that kept the data. That
backend does not allow public spaces, so **a public space has not been
tried**. The Hub must also be able to build Rust: `[[interpreters.rust]]`
with 1.97, and `index.crates.io` and `static.crates.io` in `allowed_hosts`.

**The space must be public.** A tablet has a key of its own and no Hub
account, so the Hub cannot let it into a private space. Public means that the
Hub lets everyone through to the server; the server then checks every caller.
A Hub on the `process` backend does not allow public spaces.

> **Danger: never make the space private once tablets are enrolled.** The app
> erases its settings and leaves the server when it is refused with status
> 401 or 403 for 30 minutes, and a Hub answers 401 for a private space.
> Someone must then go to every tablet and enroll it again. The server itself never
> answers a tablet with these statuses.

## Without a Hub

Run `openseat-kiosk-server` with `KIOSK_ADMIN_TOKEN` set, behind a proxy that
does `https`.

| Variable | Argument | Default | Meaning |
| --- | --- | --- | --- |
| `KIOSK_ADMIN_TOKEN` | none | none, required | At least 32 characters |
| `KIOSK_LISTEN` | `--listen` | `127.0.0.1:8080` | The address to listen on |
| `OPENSEAT_DATA_DIR` | `--data-dir` | `data` | Where the database is |
| `OPENSEAT_SOCKET` | `--socket` | none | A Unix socket, instead of an address |

## The data

Everything is in `kiosk.db` in the data directory. It must be on a local
disk, not a network share. Back it up with `sqlite3 kiosk.db ".backup copy.db"`,
which is safe while the server runs.

If the database is lost, the tablets keep showing their page with the
settings they have, but the server no longer knows them. Put a backup back
and they return by themselves.

The file holds hashes of the keys, never the keys. A PIN or password you set
is there in the clear until the tablet has it, for 24 hours at most if it
came with a token that was never used, and is then deleted. So protect the
file.

## A new admin token

Set `KIOSK_ADMIN_TOKEN` to a new value. The tablets are not affected.
