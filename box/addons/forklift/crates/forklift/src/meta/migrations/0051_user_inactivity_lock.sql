-- Inactivity lock. lock_reason tells why locked_at is set: empty for failed
-- password attempts, 'inactivity' for an account idle past the global policy.
-- unlocked_at restarts the idle clock so an unlocked account is not locked
-- again by the next sweep.

ALTER TABLE users ADD COLUMN lock_reason TEXT NOT NULL DEFAULT '';
ALTER TABLE users ADD COLUMN unlocked_at TEXT NOT NULL DEFAULT '';
