-- Runde 5: Sicherheit. Erneute Bestätigung vor kritischen Schritten, Vier Augen in der Verwaltung,
-- Passkey-Pflicht je Kontogruppe, Weitergabe des Protokolls an ein SIEM, Netze für API-Schlüssel,
-- Agenten und die Verwaltung.

SELECT set_config('bt.maintenance', 'on', true);

-- ------------------------------------------------------------------ Sitzungen

-- Mit Passkey bestätigt (für Gruppen mit Passkey-Pflicht) und Zeitpunkt der letzten Bestätigung
-- (Anmeldung oder erneute Bestätigung) für kritische Schritte.
ALTER TABLE sessions
    ADD COLUMN passkey   BOOLEAN     NOT NULL DEFAULT false,
    ADD COLUMN reauth_at TIMESTAMPTZ NOT NULL DEFAULT now();
UPDATE sessions SET passkey = (method LIKE '%Passkey%');

ALTER TABLE webauthn_challenges DROP CONSTRAINT IF EXISTS webauthn_challenges_purpose_check;
ALTER TABLE webauthn_challenges ADD CONSTRAINT webauthn_challenges_purpose_check
    CHECK (purpose IN ('register', 'login', 'mfa', 'reauth'));

-- ------------------------------------------------------------------ Passkey-Pflicht

-- Nur Passkey als zweiter Faktor (phishing-resistent); schließt die 2FA-Pflicht ein.
ALTER TABLE groups ADD COLUMN passkey_required BOOLEAN NOT NULL DEFAULT false;
ALTER TABLE groups ADD CONSTRAINT groups_passkey_needs_mfa CHECK (NOT passkey_required OR mfa_required);

-- ------------------------------------------------------------------ Vier Augen

-- Änderungen, die erst gelten, wenn ein zweiter Administrator bestätigt.
CREATE TABLE admin_changes (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind          TEXT        NOT NULL CHECK (kind IN ('make_admin', 'revoke_admin', 'mfa_off', 'passkey_off', 'retention')),
    account_id    BIGINT      REFERENCES accounts (id) ON DELETE CASCADE,
    group_id      BIGINT      REFERENCES groups (id) ON DELETE CASCADE,
    payload       JSONB       NOT NULL DEFAULT '{}',
    summary       TEXT        NOT NULL,
    requested_by  BIGINT      NOT NULL REFERENCES accounts (id),
    requested_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    status        TEXT        NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'approved', 'rejected', 'withdrawn', 'expired')),
    decided_by    BIGINT      REFERENCES accounts (id),
    decided_at    TIMESTAMPTZ,
    note          TEXT        NOT NULL DEFAULT ''
);
-- Je Ziel höchstens eine offene Änderung derselben Art.
CREATE UNIQUE INDEX admin_changes_open ON admin_changes (kind, COALESCE(account_id, 0), COALESCE(group_id, 0)) WHERE status = 'open';

-- ------------------------------------------------------------------ Netze

-- Erlaubte Netze (CIDR); leer = von überall.
ALTER TABLE api_tokens ADD COLUMN networks TEXT[] NOT NULL DEFAULT '{}';
ALTER TABLE connectors ADD COLUMN networks TEXT[] NOT NULL DEFAULT '{}';

INSERT INTO settings (key, value) VALUES
    ('admin_networks', ''),
    ('siem_last_id', '0')
ON CONFLICT (key) DO NOTHING;

-- ------------------------------------------------------------------ SIEM

-- Stand der Weitergabe je Ziel (Syslog, Webhook) für die Gesundheitsprüfung.
CREATE TABLE siem_targets (
    target         TEXT PRIMARY KEY,
    last_id        BIGINT      NOT NULL DEFAULT 0,
    sent           BIGINT      NOT NULL DEFAULT 0,
    last_ok_at     TIMESTAMPTZ,
    last_error_at  TIMESTAMPTZ,
    last_error     TEXT        NOT NULL DEFAULT ''
);
