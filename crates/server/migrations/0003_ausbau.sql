-- Ausbau: Personenarten und Stammdaten, Vorgesetzte und Konten als Verknüpfung, Ruhen,
-- Regeln mit mehreren Merkmalen, Freigabeketten mit Owner und Vorgesetzten, Vertretung,
-- Rückfragen, Sammelanträge, privilegierte Rechte auf Stunden, Benachrichtigungen.

SELECT set_config('bt.maintenance', 'on', true);

-- ------------------------------------------------------------------ Personen

ALTER TABLE persons
    ADD COLUMN kind             TEXT   NOT NULL DEFAULT 'employee' CHECK (kind IN ('employee', 'external', 'technical')),
    ADD COLUMN personnel_no     TEXT   NOT NULL DEFAULT '',
    ADD COLUMN cost_center      TEXT   NOT NULL DEFAULT '',
    ADD COLUMN location         TEXT   NOT NULL DEFAULT '',
    ADD COLUMN contract         TEXT   NOT NULL DEFAULT '',
    -- Vorgesetzte als Verknüpfung; `manager` bleibt als Text für Fälle ohne Person (z. B. Geschäftsführung).
    ADD COLUMN manager_id       BIGINT REFERENCES persons (id) ON DELETE SET NULL,
    -- Externe: Sponsor, der verlängert. Technische Konten: verantwortliche Person.
    ADD COLUMN sponsor_id       BIGINT REFERENCES persons (id) ON DELETE SET NULL,
    ADD COLUMN suspended_from   DATE,
    ADD COLUMN suspended_until  DATE,
    ADD COLUMN suspend_reason   TEXT   NOT NULL DEFAULT '';
CREATE UNIQUE INDEX persons_personnel_no ON persons (personnel_no) WHERE personnel_no <> '';
UPDATE persons p SET manager_id = m.id FROM persons m WHERE m.name = p.manager AND m.id <> p.id;

-- ------------------------------------------------------------------ Konten

-- Sieht ein Konto den Bereich (Administrator, eigene Zuweisung oder Gruppe auf dem Pfad)?
-- Vorgesetzte und Owner, die den Bereich nicht sehen, werden in Freigabeketten ersetzt.
CREATE FUNCTION bt_account_sees(account BIGINT, area BIGINT) RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (SELECT 1 FROM accounts a WHERE a.id = account AND a.is_admin AND a.active)
        OR EXISTS (SELECT 1 FROM area_grants g WHERE g.area_id = ANY (bt_area_path(area))
                   AND (g.account_id = account
                        OR g.group_id IN (SELECT m.group_id FROM group_members m WHERE m.account_id = account)))
$$;

ALTER TABLE accounts
    ADD COLUMN person_id     BIGINT  UNIQUE REFERENCES persons (id) ON DELETE SET NULL,
    ADD COLUMN email         TEXT    NOT NULL DEFAULT '',
    ADD COLUMN notify_email  BOOLEAN NOT NULL DEFAULT true;

-- ------------------------------------------------------------------ Rollen: Regeln mit mehreren Merkmalen

-- Innerhalb eines Merkmals gilt „oder“, zwischen Merkmalen „und“; leer heißt egal.
ALTER TABLE roles
    ADD COLUMN rule_depts         TEXT[] NOT NULL DEFAULT '{}',
    ADD COLUMN rule_functions     TEXT[] NOT NULL DEFAULT '{}',
    ADD COLUMN rule_locations     TEXT[] NOT NULL DEFAULT '{}',
    ADD COLUMN rule_cost_centers  TEXT[] NOT NULL DEFAULT '{}',
    ADD COLUMN rule_contracts     TEXT[] NOT NULL DEFAULT '{}',
    ADD COLUMN rule_kinds         TEXT[] NOT NULL DEFAULT '{employee}',
    ADD COLUMN chain              TEXT[] NOT NULL DEFAULT '{}';
UPDATE roles SET
    rule_depts = CASE WHEN rule_dept IS NULL THEN '{}' ELSE ARRAY[rule_dept] END,
    rule_functions = CASE WHEN rule_function IS NULL THEN '{}' ELSE ARRAY[rule_function] END;
ALTER TABLE roles DROP COLUMN rule_dept, DROP COLUMN rule_function;

-- Passt ein Wert zu einer Liste? Leere Liste heißt egal, Groß- und Kleinschreibung zählt nicht.
CREATE FUNCTION bt_rule_has(vals TEXT[], val TEXT) RETURNS BOOLEAN
LANGUAGE sql IMMUTABLE AS $$
    SELECT cardinality(vals) = 0 OR lower(val) = ANY (SELECT lower(v) FROM unnest(vals) AS v)
$$;

-- ------------------------------------------------------------------ Katalog: privilegiert, Freigabekette

ALTER TABLE catalog
    ADD COLUMN privileged  BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN max_hours   INTEGER CHECK (max_hours BETWEEN 1 AND 72),
    ADD COLUMN chain       TEXT[]  NOT NULL DEFAULT '{}';

-- Privilegierte Rechte laufen nach Stunden ab.
ALTER TABLE person_grants ADD COLUMN expires_at TIMESTAMPTZ;
CREATE INDEX person_grants_expires ON person_grants (expires_at) WHERE expires_at IS NOT NULL;

-- ------------------------------------------------------------------ Anträge

CREATE SEQUENCE request_batches;
ALTER TABLE requests
    ADD COLUMN chain            TEXT[]  NOT NULL DEFAULT '{area}',
    ADD COLUMN hours            INTEGER CHECK (hours BETWEEN 1 AND 72),
    ADD COLUMN batch_id         BIGINT,
    ADD COLUMN decision_reason  TEXT    NOT NULL DEFAULT '',
    ADD COLUMN reminded_at      TIMESTAMPTZ,
    ADD COLUMN escalated_at     TIMESTAMPTZ;
UPDATE requests SET chain = CASE WHEN approvals_needed >= 2 THEN '{area,second}'::text[] ELSE '{area}'::text[] END;
CREATE INDEX requests_batch ON requests (batch_id) WHERE batch_id IS NOT NULL;

-- Welche Schritte eine Freigabe erfüllt hat, und ob jemand in Vertretung entschieden hat.
-- account_id ist, wer geklickt hat; for_account, für wen in Vertretung entschieden wurde.
ALTER TABLE request_approvals
    ADD COLUMN steps        TEXT[] NOT NULL DEFAULT '{area}',
    ADD COLUMN for_account  BIGINT REFERENCES accounts (id) ON DELETE SET NULL,
    ADD COLUMN for_name     TEXT   NOT NULL DEFAULT '';

CREATE TABLE request_comments (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    request_id  BIGINT      NOT NULL REFERENCES requests (id) ON DELETE CASCADE,
    account_id  BIGINT      REFERENCES accounts (id) ON DELETE SET NULL,
    name        TEXT        NOT NULL,
    text        TEXT        NOT NULL,
    at          TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX request_comments_request ON request_comments (request_id);
ALTER TABLE request_comments ENABLE ROW LEVEL SECURITY;
ALTER TABLE request_comments FORCE ROW LEVEL SECURITY;
CREATE POLICY request_comments_visible ON request_comments
    USING (request_id IN (SELECT id FROM requests))
    WITH CHECK (request_id IN (SELECT id FROM requests));

-- ------------------------------------------------------------------ Vertretung

CREATE TABLE delegations (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account_id   BIGINT      NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    delegate_id  BIGINT      NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    starts       DATE        NOT NULL,
    ends         DATE        NOT NULL,
    reason       TEXT        NOT NULL DEFAULT '',
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK (account_id <> delegate_id),
    CHECK (ends >= starts)
);
CREATE INDEX delegations_delegate ON delegations (delegate_id, ends);

-- ------------------------------------------------------------------ Benachrichtigungen

-- Ohne Konto: Nachricht für den Teams-Kanal.
CREATE TABLE notifications (
    id             BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account_id     BIGINT      REFERENCES accounts (id) ON DELETE CASCADE,
    subject        TEXT        NOT NULL,
    body           TEXT        NOT NULL,
    link           TEXT        NOT NULL DEFAULT '',
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    read_at        TIMESTAMPTZ,
    sent_at        TIMESTAMPTZ,
    send_error     TEXT        NOT NULL DEFAULT '',
    send_attempts  INTEGER     NOT NULL DEFAULT 0
);
CREATE INDEX notifications_account ON notifications (account_id, created_at DESC);
CREATE INDEX notifications_unsent ON notifications (id) WHERE sent_at IS NULL;

-- Verhindert doppelte Erinnerungen (z. B. „Ablauf von Recht 12 am 27.11.“ nur einmal).
CREATE TABLE notification_keys (
    key  TEXT        PRIMARY KEY,
    at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
