CREATE TABLE IF NOT EXISTS shares (
    id            TEXT PRIMARY KEY NOT NULL CHECK (length(id) = 32 AND id NOT GLOB '*[^0-9a-f]*'),
    owner_id      INTEGER REFERENCES users(id),
    guest_hash    TEXT,
    request_hash  TEXT UNIQUE NOT NULL CHECK (length(request_hash) = 64 AND request_hash NOT GLOB '*[^0-9a-f]*'),
    payload_hash  BLOB NOT NULL,
    width         INTEGER NOT NULL CHECK (width > 0),
    height        INTEGER NOT NULL CHECK (height > 0),
    byte_count    INTEGER NOT NULL CHECK (byte_count > 0),
    created_at    INTEGER NOT NULL,
    caption       TEXT NOT NULL DEFAULT '',
    CHECK ((owner_id IS NULL) != (guest_hash IS NULL))
);

CREATE INDEX IF NOT EXISTS gallery_order ON shares(owner_id, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS reports (
    share_id      TEXT NOT NULL REFERENCES shares(id) ON DELETE CASCADE,
    reason        TEXT NOT NULL,
    reported_at   INTEGER NOT NULL,
    PRIMARY KEY (share_id, reason)
);
