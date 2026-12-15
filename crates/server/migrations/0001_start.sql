-- Erster Stand für PostgreSQL (ab Version 17, empfohlen 18).
-- Läuft als Eigentümerrolle (bt_owner). Der Dienst arbeitet später mit einer Rolle, die nur
-- Daten lesen und schreiben darf (bt_app); die Rechte vergibt der Dienst nach den Migrationen.

-- ------------------------------------------------------------------ Konten und Anmeldung

CREATE TABLE accounts (
    id              BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    username        TEXT        NOT NULL CHECK (username = lower(username)),
    display_name    TEXT        NOT NULL,
    password_hash   TEXT        NOT NULL,
    is_admin        BOOLEAN     NOT NULL DEFAULT false,
    active          BOOLEAN     NOT NULL DEFAULT true,
    totp_secret     BYTEA,
    totp_pending    BYTEA,
    totp_last_step  BIGINT      NOT NULL DEFAULT 0,
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_login_at   TIMESTAMPTZ
);
CREATE UNIQUE INDEX accounts_username ON accounts (username);

CREATE TABLE recovery_codes (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account_id  BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    code_hash   TEXT   NOT NULL,
    used_at     TIMESTAMPTZ
);
CREATE INDEX recovery_codes_account ON recovery_codes (account_id);

CREATE TABLE sessions (
    token_hash    TEXT        PRIMARY KEY,
    account_id    BIGINT      NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    stage         TEXT        NOT NULL CHECK (stage IN ('mfa', 'setup', 'full')),
    csrf          TEXT        NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX sessions_account ON sessions (account_id);

-- Fehlversuche bei der Anmeldung, gemeinsam für alle Instanzen des Dienstes.
CREATE TABLE login_failures (
    key  TEXT        NOT NULL,
    at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX login_failures_key ON login_failures (key, at);

-- ------------------------------------------------------------------ Kontogruppen, Bereiche, Stufen

CREATE TABLE groups (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name          TEXT    NOT NULL,
    description   TEXT    NOT NULL DEFAULT '',
    mfa_required  BOOLEAN NOT NULL DEFAULT false
);
CREATE UNIQUE INDEX groups_name ON groups (lower(name));

CREATE TABLE group_members (
    group_id    BIGINT NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    account_id  BIGINT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    PRIMARY KEY (group_id, account_id)
);
CREATE INDEX group_members_account ON group_members (account_id);

CREATE TABLE areas (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    parent_id  BIGINT REFERENCES areas (id),
    kind       TEXT   NOT NULL CHECK (kind IN ('company', 'subsidiary', 'unit')),
    name       TEXT   NOT NULL
);
CREATE UNIQUE INDEX areas_sibling_name ON areas (COALESCE(parent_id, 0), lower(name));
CREATE INDEX areas_parent ON areas (parent_id);

CREATE TABLE area_grants (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    area_id     BIGINT NOT NULL REFERENCES areas (id) ON DELETE CASCADE,
    account_id  BIGINT REFERENCES accounts (id) ON DELETE CASCADE,
    group_id    BIGINT REFERENCES groups (id) ON DELETE CASCADE,
    level       BIGINT NOT NULL CHECK (level BETWEEN 1 AND 3),
    CHECK (num_nonnulls(account_id, group_id) = 1)
);
CREATE UNIQUE INDEX area_grants_account ON area_grants (area_id, account_id) WHERE account_id IS NOT NULL;
CREATE UNIQUE INDEX area_grants_group ON area_grants (area_id, group_id) WHERE group_id IS NOT NULL;

-- ------------------------------------------------------------------ Personen, Rechte, Anträge

CREATE TABLE persons (
    id        BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    area_id   BIGINT NOT NULL REFERENCES areas (id),
    name      TEXT   NOT NULL,
    initials  TEXT   NOT NULL,
    email     TEXT   NOT NULL,
    dept      TEXT   NOT NULL,
    function  TEXT   NOT NULL,
    since     TEXT   NOT NULL,
    manager   TEXT   NOT NULL,
    status    TEXT   NOT NULL CHECK (status IN ('active', 'joining', 'leaving', 'moving'))
);
CREATE INDEX persons_area ON persons (area_id);

CREATE TABLE catalog (
    id       BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    title    TEXT NOT NULL,
    section  TEXT NOT NULL,
    system   TEXT NOT NULL,
    name     TEXT NOT NULL,
    tech     TEXT NOT NULL,
    level    TEXT NOT NULL,
    risk     TEXT NOT NULL CHECK (risk IN ('low', 'medium', 'high'))
);

CREATE TABLE person_grants (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    person_id   BIGINT      NOT NULL REFERENCES persons (id) ON DELETE CASCADE,
    catalog_id  BIGINT      NOT NULL REFERENCES catalog (id),
    source      TEXT        NOT NULL,
    exception   BOOLEAN     NOT NULL DEFAULT false,
    chain       JSONB       NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX person_grants_person ON person_grants (person_id);

CREATE TABLE events (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    person_id  BIGINT NOT NULL REFERENCES persons (id) ON DELETE CASCADE,
    weekday    TEXT   NOT NULL,
    day        TEXT   NOT NULL,
    date       TEXT   NOT NULL,
    time       TEXT   NOT NULL,
    kind       TEXT   NOT NULL,
    detail     TEXT   NOT NULL,
    state      TEXT   NOT NULL,
    tone       TEXT   NOT NULL
);
CREATE INDEX events_person ON events (person_id);

CREATE TABLE requests (
    id                 BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    person_id          BIGINT      NOT NULL REFERENCES persons (id) ON DELETE CASCADE,
    catalog_id         BIGINT      NOT NULL REFERENCES catalog (id),
    change             TEXT        NOT NULL CHECK (change IN ('grant', 'revoke')),
    reason             TEXT        NOT NULL,
    requested_by       BIGINT      REFERENCES accounts (id) ON DELETE SET NULL,
    requested_by_name  TEXT        NOT NULL,
    status             TEXT        NOT NULL CHECK (status IN ('open', 'approved', 'rejected')),
    decided_by_name    TEXT        NOT NULL DEFAULT '',
    decided_at         TIMESTAMPTZ,
    created_at         TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX requests_person ON requests (person_id);
CREATE INDEX requests_open ON requests (status) WHERE status = 'open';

CREATE TABLE drifts (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    area_id      BIGINT NOT NULL REFERENCES areas (id),
    person_id    BIGINT REFERENCES persons (id) ON DELETE CASCADE,
    object       TEXT   NOT NULL,
    who          TEXT   NOT NULL,
    since        TEXT   NOT NULL,
    finding      TEXT   NOT NULL,
    tone         TEXT   NOT NULL,
    resolved_at  TIMESTAMPTZ,
    resolved_by  TEXT   NOT NULL DEFAULT '',
    resolution   TEXT   NOT NULL DEFAULT ''
);
CREATE INDEX drifts_area ON drifts (area_id);

-- ------------------------------------------------------------------ Protokoll

-- Nach Monaten aufgeteilt; der Dienst legt die nächsten Monate selbst an. Die Standardpartition
-- fängt alles auf, was sonst nirgends hinpasst, damit nie ein Eintrag verloren geht.
CREATE TABLE audit (
    id         BIGINT GENERATED ALWAYS AS IDENTITY,
    at         TIMESTAMPTZ NOT NULL,
    actor      TEXT        NOT NULL,
    action     TEXT        NOT NULL,
    detail     TEXT        NOT NULL,
    prev_hash  TEXT        NOT NULL,
    hash       TEXT        NOT NULL,
    PRIMARY KEY (id, at)
) PARTITION BY RANGE (at);
CREATE TABLE audit_default PARTITION OF audit DEFAULT;
CREATE INDEX audit_id ON audit (id);

-- ------------------------------------------------------------------ Row-Level Security

-- Bereiche, die das Konto der laufenden Transaktion sehen darf. Der Dienst setzt
-- `bt.account_id` mit set_config(..., true) zu Beginn jeder Transaktion, die Personendaten
-- liest oder schreibt. Ohne gesetztes Konto ist nichts sichtbar. Die Regeln entsprechen
-- model::access: Stufen gelten nach unten, Administratoren sehen alles.
CREATE FUNCTION bt_visible_areas() RETURNS BIGINT[]
LANGUAGE sql STABLE AS $$
    WITH RECURSIVE me AS (
        SELECT NULLIF(current_setting('bt.account_id', true), '')::BIGINT AS id
    ),
    granted AS (
        SELECT g.area_id
        FROM area_grants g, me
        WHERE g.account_id = me.id
           OR g.group_id IN (SELECT m.group_id FROM group_members m WHERE m.account_id = me.id)
    ),
    tree AS (
        SELECT a.id FROM areas a WHERE a.id IN (SELECT area_id FROM granted)
        UNION
        SELECT a.id FROM areas a JOIN tree t ON a.parent_id = t.id
    )
    SELECT CASE
        WHEN EXISTS (SELECT 1 FROM accounts a, me WHERE a.id = me.id AND a.is_admin AND a.active)
            THEN (SELECT array_agg(id) FROM areas)
        ELSE (SELECT array_agg(id) FROM tree)
    END
$$;

ALTER TABLE persons ENABLE ROW LEVEL SECURITY;
ALTER TABLE persons FORCE ROW LEVEL SECURITY;
CREATE POLICY persons_visible ON persons
    USING (area_id = ANY ((SELECT bt_visible_areas())::BIGINT[]))
    WITH CHECK (area_id = ANY ((SELECT bt_visible_areas())::BIGINT[]));

ALTER TABLE drifts ENABLE ROW LEVEL SECURITY;
ALTER TABLE drifts FORCE ROW LEVEL SECURITY;
CREATE POLICY drifts_visible ON drifts
    USING (area_id = ANY ((SELECT bt_visible_areas())::BIGINT[]))
    WITH CHECK (area_id = ANY ((SELECT bt_visible_areas())::BIGINT[]));

ALTER TABLE person_grants ENABLE ROW LEVEL SECURITY;
ALTER TABLE person_grants FORCE ROW LEVEL SECURITY;
CREATE POLICY person_grants_visible ON person_grants
    USING (person_id IN (SELECT id FROM persons))
    WITH CHECK (person_id IN (SELECT id FROM persons));

ALTER TABLE events ENABLE ROW LEVEL SECURITY;
ALTER TABLE events FORCE ROW LEVEL SECURITY;
CREATE POLICY events_visible ON events
    USING (person_id IN (SELECT id FROM persons))
    WITH CHECK (person_id IN (SELECT id FROM persons));

ALTER TABLE requests ENABLE ROW LEVEL SECURITY;
ALTER TABLE requests FORCE ROW LEVEL SECURITY;
CREATE POLICY requests_visible ON requests
    USING (person_id IN (SELECT id FROM persons))
    WITH CHECK (person_id IN (SELECT id FROM persons));
