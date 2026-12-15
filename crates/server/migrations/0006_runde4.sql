-- Runde 4: Kosten je Recht, Ausstattung (Schlüssel, Zutrittskarten, Geräte), Checklisten für Ein- und
-- Austritt, API-Zugänge für andere Systeme, Wartungsläufe für die Gesundheitsprüfung, Sprache am Konto.
--
-- Ausstattung und Checklisten haben keine Row-Level Security: Umsetzende Gruppen (z. B. Haustechnik)
-- arbeiten sie ab, ohne den Bereich der Person zu sehen. Die Routen filtern ausdrücklich (wie bei Aufgaben).

SELECT set_config('bt.maintenance', 'on', true);

-- ------------------------------------------------------------------ Kosten

-- Monatliche Kosten eines Rechts (z. B. Lizenz), in Euro. Leer = keine Kosten hinterlegt.
ALTER TABLE catalog ADD COLUMN monthly_cost NUMERIC(10, 2) CHECK (monthly_cost IS NULL OR monthly_cost >= 0);

-- ------------------------------------------------------------------ Ausstattung

CREATE TABLE assets (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    area_id      BIGINT      NOT NULL REFERENCES areas (id),
    kind         TEXT        NOT NULL CHECK (kind IN ('key', 'card', 'device', 'other')),
    label        TEXT        NOT NULL,
    description  TEXT        NOT NULL DEFAULT '',
    -- Wer ausgibt und zurücknimmt (z. B. Haustechnik, IT-Betrieb).
    group_id     BIGINT      REFERENCES groups (id) ON DELETE SET NULL,
    status       TEXT        NOT NULL DEFAULT 'available' CHECK (status IN ('available', 'issued', 'lost', 'retired')),
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX assets_label ON assets (kind, lower(label));

CREATE TABLE asset_issues (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    asset_id     BIGINT      NOT NULL REFERENCES assets (id) ON DELETE CASCADE,
    person_id    BIGINT      NOT NULL REFERENCES persons (id) ON DELETE CASCADE,
    issued_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    issued_by    TEXT        NOT NULL,
    due_back     DATE,
    returned_at  TIMESTAMPTZ,
    returned_by  TEXT        NOT NULL DEFAULT '',
    -- zurückgegeben oder verloren
    outcome      TEXT        NOT NULL DEFAULT '' CHECK (outcome IN ('', 'returned', 'lost')),
    note         TEXT        NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX asset_issues_open ON asset_issues (asset_id) WHERE returned_at IS NULL;
CREATE INDEX asset_issues_person ON asset_issues (person_id);

-- ------------------------------------------------------------------ Checklisten

CREATE TABLE checklist_templates (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind       TEXT    NOT NULL CHECK (kind IN ('join', 'leave')),
    title      TEXT    NOT NULL,
    hint       TEXT    NOT NULL DEFAULT '',
    group_id   BIGINT  REFERENCES groups (id) ON DELETE SET NULL,
    -- Nur für Personen in diesem Bereich (mit Unterbereichen); leer = alle.
    area_id    BIGINT  REFERENCES areas (id) ON DELETE CASCADE,
    -- Fällig relativ zum Eintritt bzw. Austritt, z. B. -3 = drei Tage vorher.
    days       INTEGER NOT NULL DEFAULT 0 CHECK (days BETWEEN -90 AND 90),
    position   INTEGER NOT NULL DEFAULT 0,
    active     BOOLEAN NOT NULL DEFAULT true
);

CREATE TABLE checklist_items (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    person_id    BIGINT      NOT NULL REFERENCES persons (id) ON DELETE CASCADE,
    kind         TEXT        NOT NULL CHECK (kind IN ('join', 'leave')),
    template_id  BIGINT      REFERENCES checklist_templates (id) ON DELETE SET NULL,
    -- Rückgabe einer ausgegebenen Sache beim Austritt.
    issue_id     BIGINT      REFERENCES asset_issues (id) ON DELETE CASCADE,
    title        TEXT        NOT NULL,
    hint         TEXT        NOT NULL DEFAULT '',
    group_id     BIGINT      REFERENCES groups (id) ON DELETE SET NULL,
    person_name  TEXT        NOT NULL,
    person_info  TEXT        NOT NULL DEFAULT '',
    due_date     DATE,
    done_at      TIMESTAMPTZ,
    done_by      TEXT        NOT NULL DEFAULT '',
    note         TEXT        NOT NULL DEFAULT '',
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX checklist_items_template ON checklist_items (person_id, kind, template_id) WHERE template_id IS NOT NULL;
CREATE UNIQUE INDEX checklist_items_issue ON checklist_items (issue_id) WHERE issue_id IS NOT NULL;
CREATE INDEX checklist_items_open ON checklist_items (group_id) WHERE done_at IS NULL;

-- ------------------------------------------------------------------ API-Zugänge

-- Schlüssel für andere Systeme. Ein Schlüssel handelt im Namen eines Kontos (mit dessen Stufen und
-- unter Row-Level Security), nur lesend oder auch schreibend; Verwaltung geht nie über ihn.
CREATE TABLE api_tokens (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account_id    BIGINT      NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    name          TEXT        NOT NULL,
    token_hash    TEXT        NOT NULL UNIQUE,
    scope         TEXT        NOT NULL CHECK (scope IN ('read', 'write')),
    created_by    TEXT        NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at    TIMESTAMPTZ,
    last_used_at  TIMESTAMPTZ,
    revoked_at    TIMESTAMPTZ
);

-- ------------------------------------------------------------------ Betrieb

-- Letzter Lauf je Hintergrundaufgabe, für die Gesundheitsprüfung und Warnungen.
CREATE TABLE maintenance_runs (
    job            TEXT        PRIMARY KEY,
    last_ok_at     TIMESTAMPTZ,
    last_error_at  TIMESTAMPTZ,
    last_error     TEXT        NOT NULL DEFAULT '',
    runs           BIGINT      NOT NULL DEFAULT 0
);

-- ------------------------------------------------------------------ Sprache

ALTER TABLE accounts ADD COLUMN language TEXT NOT NULL DEFAULT 'de' CHECK (language IN ('de', 'en'));

SELECT set_config('bt.maintenance', '', true);
