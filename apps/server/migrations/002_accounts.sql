CREATE TABLE IF NOT EXISTS users (
    id             INTEGER PRIMARY KEY,
    username       TEXT NOT NULL UNIQUE COLLATE NOCASE,
    password_hash  TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sessions (
    token_hash   TEXT PRIMARY KEY NOT NULL,
    user_id      INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    desktop      INTEGER NOT NULL CHECK (desktop IN (0, 1)),
    expires_at   INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS session_expiry ON sessions(expires_at);
CREATE INDEX IF NOT EXISTS user_sessions ON sessions(user_id);

-- A pending desktop grant lives only as long as its approving browser session.
CREATE TABLE IF NOT EXISTS authorization_codes (
    code_hash     TEXT PRIMARY KEY NOT NULL,
    browser_hash  TEXT NOT NULL REFERENCES sessions(token_hash) ON DELETE CASCADE,
    redirect_uri  TEXT NOT NULL,
    challenge     TEXT NOT NULL,
    expires_at    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS grant_expiry ON authorization_codes(expires_at);
CREATE INDEX IF NOT EXISTS browser_grants ON authorization_codes(browser_hash);
