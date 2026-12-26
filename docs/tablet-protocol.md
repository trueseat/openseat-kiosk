# What the app and the server say to each other

Read on 2026-12-26 from the source of FreeKiosk 2.2.1-beta.3
(`src/utils/CloudSyncService.ts`, `CloudCommandService.ts`, `storage.ts`).
On the same day the app's own code for enrolling, heartbeats and commands was
run against this server, with the Android parts simulated. Enrolling, the
PIN, settings, commands and removal worked. Screenshots were tried only with
a tablet of our own making. Nothing was tried on a real tablet.

The tablet always calls the server. Every path ends with `/`. All but the
first carry `Authorization: Bearer <api_key>`.

| Call | What it does |
| --- | --- |
| `POST /api/v1/devices/enroll/` | Trades a token for a `device_id` and an `api_key`. The app then erases its settings. |
| `POST /api/v1/devices/{id}/heartbeat/` | Every 30 seconds: state and settings up, changes down |
| `GET /api/v1/devices/{id}/commands/` | Fetches commands, when the heartbeat said there are some |
| `POST /api/v1/commands/{id}/result/` | Says how a command went |
| `POST /api/v1/devices/{id}/screenshot/` | Sends a PNG, as a form with the field `image` |
| `GET /api/v1/devices/{id}/updates/` | Apps to install. Always an empty list here |
| `POST /api/v1/devices/{id}/unenroll/` | The tablet leaves |

## Things that are easy to get wrong

*   **401 and 403 erase the tablet** after at least 5 refusals over 30
    minutes. This server answers an unknown key with 404, which the app
    ignores and tries again.
*   **Settings** go down with `sync_action: "apply"`, a `config` object and a
    higher `config_version`. The app applies only the settings that are in
    the object, and ignores a setting it does not know. It reads
    `sensitive_config` only when `config` is an object.
*   The app reports the version it applied in its next heartbeat. That is the
    only confirmation there is.
*   **The tablet sends its own passwords** in `sensitive_config` with every
    heartbeat. The server drops them unread.
*   **Commands** must be handed over once. The app does not report a command
    that it finds expired by its own clock. Results may come late or twice.
*   After `reboot` the app reports success once it runs again.
*   `error` in an answer to `enroll` must be text: the app shows it. Any
    answer but "cannot reach the server" ends the attempt.
*   The code to scan is `{"url": "...", "token": "..."}`. The token matches
    `^[A-Za-z0-9]{4,32}$`.

## Not served

*   Playlists (`/playlist/`): the app does not ask while the heartbeat has no
    `playlist_version`.
*   App installs: see the [design](designs/server.md#not-in-this-version).
