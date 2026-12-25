-- Raised on every password change; a token is good only while it carries the current value.
ALTER TABLE users ADD COLUMN token_version INTEGER NOT NULL DEFAULT 0;
