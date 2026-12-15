-- Sicherheitsprüfung November 2026 (nur erweitern, siehe db.rs migration_rules).

-- Mitglied aus einer Gruppe mit 2FA- oder Passkey-Pflicht entfernen schwächt den Schutz des Kontos
-- genauso wie das Abschalten der Pflicht: daher ebenfalls vier Augen.
ALTER TABLE admin_changes DROP CONSTRAINT IF EXISTS admin_changes_kind_check;
ALTER TABLE admin_changes ADD CONSTRAINT admin_changes_kind_check
    CHECK (kind IN ('make_admin', 'revoke_admin', 'mfa_off', 'passkey_off', 'retention', 'sso', 'member_remove'));

-- Microsoft-Konto bewusst verknüpfen (Mein Konto): Konto, für das der Ablauf gestartet wurde.
-- Ersetzt die automatische Verknüpfung über die E-Mail-Adresse für Administratoren („nOAuth“).
ALTER TABLE oidc_states ADD COLUMN IF NOT EXISTS link_account BIGINT REFERENCES accounts (id) ON DELETE CASCADE;
