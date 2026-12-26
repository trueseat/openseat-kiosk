-- Times are milliseconds since 1970, UTC. JSON is stored as text.

CREATE TABLE tokens (
    id         TEXT PRIMARY KEY,
    hash       BLOB NOT NULL UNIQUE,
    name       TEXT,
    config     TEXT,             -- settings the tablet gets when it enrolls
    secrets    TEXT,             -- PIN and passwords, gone once the token is used or expired
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
) STRICT;

CREATE TABLE devices (
    id                TEXT PRIMARY KEY,
    key_hash          BLOB NOT NULL UNIQUE,
    name              TEXT NOT NULL,
    info              TEXT NOT NULL,              -- what the tablet said of itself when it enrolled
    enrolled_at       INTEGER NOT NULL,
    last_seen_at      INTEGER,
    status            TEXT,                       -- the last heartbeat, without settings and secrets
    reported_config   TEXT,                       -- the settings the tablet runs with
    reported_version  INTEGER NOT NULL DEFAULT 0, -- the last change the tablet applied
    config_version    INTEGER NOT NULL DEFAULT 0, -- the last change made here
    pending_config    TEXT,                       -- changes the tablet has not confirmed
    pending_secrets   TEXT,                       -- deleted once the tablet confirms
    removed           INTEGER NOT NULL DEFAULT 0  -- kept only to tell the tablet to leave
) STRICT;

CREATE TABLE commands (
    id          TEXT PRIMARY KEY,
    device_id   TEXT NOT NULL REFERENCES devices (id) ON DELETE CASCADE,
    type        TEXT NOT NULL,
    params      TEXT NOT NULL,
    state       TEXT NOT NULL CHECK (state IN ('pending', 'sent', 'success', 'error', 'expired')),
    result      TEXT,
    error       TEXT,
    created_at  INTEGER NOT NULL,
    expires_at  INTEGER NOT NULL,
    sent_at     INTEGER,
    finished_at INTEGER
) STRICT;
CREATE INDEX commands_device ON commands (device_id, state);

CREATE TABLE screenshots (
    device_id   TEXT PRIMARY KEY REFERENCES devices (id) ON DELETE CASCADE,
    image       BLOB NOT NULL,
    received_at INTEGER NOT NULL
) STRICT;
