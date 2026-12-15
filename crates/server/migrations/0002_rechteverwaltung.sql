-- Rechteverwaltung: Rollen (Rechtepakete mit Regeln), Katalogpflege, Funktionstrennung,
-- befristete Rechte, mehrstufige Freigaben, Ein- und Austritte mit Datum, Rezertifizierung.

-- ------------------------------------------------------------------ Hilfsfunktionen

-- Wartungsläufe (Befristungen, Austritte) laufen als Eigentümerrolle und müssen alle Zeilen
-- sehen. Das gilt nur, wenn die Eigentümerrolle es in ihrer Transaktion ausdrücklich verlangt.
-- Die Betriebsrolle besitzt die Tabellen nicht und kommt so nie an der Row-Level Security vorbei.
CREATE FUNCTION bt_maintenance() RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT COALESCE(current_setting('bt.maintenance', true), '') = 'on'
       AND current_user = (SELECT pg_get_userbyid(relowner)::text FROM pg_class WHERE oid = 'public.persons'::regclass)
$$;

-- Ein Bereich und alle darüber, bis zur Firma.
CREATE FUNCTION bt_area_path(area BIGINT) RETURNS BIGINT[]
LANGUAGE sql STABLE AS $$
    WITH RECURSIVE up AS (
        SELECT id, parent_id, 0 AS depth FROM areas WHERE id = area
        UNION ALL
        SELECT a.id, a.parent_id, up.depth + 1 FROM areas a JOIN up ON a.id = up.parent_id WHERE up.depth < 64
    )
    SELECT COALESCE(array_agg(id), ARRAY[]::BIGINT[]) FROM up
$$;

CREATE POLICY persons_maintenance ON persons USING (bt_maintenance()) WITH CHECK (bt_maintenance());
CREATE POLICY drifts_maintenance ON drifts USING (bt_maintenance()) WITH CHECK (bt_maintenance());

-- Die folgenden Änderungen an Personendaten brauchen den Wartungsmodus.
SELECT set_config('bt.maintenance', 'on', true);

-- ------------------------------------------------------------------ Katalog und Funktionstrennung

ALTER TABLE catalog
    ADD COLUMN description TEXT    NOT NULL DEFAULT '',
    ADD COLUMN owner_id    BIGINT  REFERENCES accounts (id) ON DELETE SET NULL,
    ADD COLUMN max_days    INTEGER CHECK (max_days BETWEEN 1 AND 3650),
    ADD COLUMN active      BOOLEAN NOT NULL DEFAULT true;
CREATE UNIQUE INDEX catalog_title ON catalog (lower(title));

-- Zwei Rechte, die eine Person nicht zugleich haben soll (z. B. Bestellen und Freigeben).
CREATE TABLE catalog_conflicts (
    id      BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    a_id    BIGINT NOT NULL REFERENCES catalog (id) ON DELETE CASCADE,
    b_id    BIGINT NOT NULL REFERENCES catalog (id) ON DELETE CASCADE,
    reason  TEXT   NOT NULL,
    CHECK (a_id < b_id),
    UNIQUE (a_id, b_id)
);

-- ------------------------------------------------------------------ Rollen

CREATE TABLE roles (
    id              BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    area_id         BIGINT      NOT NULL REFERENCES areas (id),
    name            TEXT        NOT NULL,
    description     TEXT        NOT NULL DEFAULT '',
    owner_id        BIGINT      REFERENCES accounts (id) ON DELETE SET NULL,
    -- Regel: gilt für Personen im Bereich und darunter, optional nur mit dieser Abteilung/Funktion.
    auto            BOOLEAN     NOT NULL DEFAULT false,
    rule_dept       TEXT,
    rule_function   TEXT,
    recertified_at  TIMESTAMPTZ,
    recertified_by  TEXT        NOT NULL DEFAULT '',
    created_at      TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE UNIQUE INDEX roles_name ON roles (lower(name));
CREATE INDEX roles_area ON roles (area_id);

CREATE TABLE role_items (
    role_id     BIGINT NOT NULL REFERENCES roles (id) ON DELETE CASCADE,
    catalog_id  BIGINT NOT NULL REFERENCES catalog (id),
    PRIMARY KEY (role_id, catalog_id)
);

-- Risiko einer Rolle: das höchste ihrer Rechte.
CREATE FUNCTION bt_role_risk(role BIGINT) RETURNS TEXT
LANGUAGE sql STABLE AS $$
    SELECT CASE MAX(CASE c.risk WHEN 'high' THEN 3 WHEN 'medium' THEN 2 ELSE 1 END)
               WHEN 3 THEN 'high' WHEN 2 THEN 'medium' ELSE 'low' END
    FROM role_items ri JOIN catalog c ON c.id = ri.catalog_id
    WHERE ri.role_id = role
$$;

CREATE TABLE person_roles (
    person_id    BIGINT      NOT NULL REFERENCES persons (id) ON DELETE CASCADE,
    role_id      BIGINT      NOT NULL REFERENCES roles (id) ON DELETE CASCADE,
    via          TEXT        NOT NULL CHECK (via IN ('rule', 'manual')),
    assigned_by  TEXT        NOT NULL DEFAULT '',
    valid_until  DATE,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (person_id, role_id)
);
CREATE INDEX person_roles_role ON person_roles (role_id);

-- ------------------------------------------------------------------ Rechte der Personen

-- Eine Zeile je Herkunft: dasselbe Recht kann direkt und über mehrere Rollen kommen.
ALTER TABLE person_grants
    ADD COLUMN role_id      BIGINT REFERENCES roles (id) ON DELETE CASCADE,
    ADD COLUMN valid_until  DATE,
    ADD COLUMN granted_by   TEXT NOT NULL DEFAULT '';
CREATE UNIQUE INDEX person_grants_origin ON person_grants (person_id, catalog_id, role_id) NULLS NOT DISTINCT;
CREATE INDEX person_grants_valid_until ON person_grants (valid_until) WHERE valid_until IS NOT NULL;

-- ------------------------------------------------------------------ Personen: Ein- und Austritt

ALTER TABLE persons
    ADD COLUMN entry_date  DATE,
    ADD COLUMN exit_date   DATE,
    ADD COLUMN left_at     TIMESTAMPTZ;
UPDATE persons
SET entry_date = to_date(substring(since FROM '[0-9]{2}\.[0-9]{2}\.[0-9]{4}'), 'DD.MM.YYYY')
WHERE since ~ '[0-9]{2}\.[0-9]{2}\.[0-9]{4}';
UPDATE persons SET entry_date = current_date WHERE entry_date IS NULL;
ALTER TABLE persons ALTER COLUMN entry_date SET NOT NULL, ALTER COLUMN entry_date SET DEFAULT current_date;
ALTER TABLE persons DROP COLUMN since;
ALTER TABLE persons DROP CONSTRAINT persons_status_check;
ALTER TABLE persons ADD CONSTRAINT persons_status_check CHECK (status IN ('active', 'joining', 'leaving', 'moving', 'left'));
CREATE INDEX persons_exit ON persons (exit_date) WHERE exit_date IS NOT NULL AND left_at IS NULL;

-- Termine ergeben sich jetzt aus Eintritts-, Austritts- und Ablaufdaten.
DROP TABLE events;

-- ------------------------------------------------------------------ Anträge

ALTER TABLE requests
    ALTER COLUMN catalog_id DROP NOT NULL,
    -- Gelöschte Rollen verschwinden nicht aus dem Verlauf: der Name bleibt in target_name.
    ADD COLUMN role_id           BIGINT   REFERENCES roles (id) ON DELETE SET NULL,
    ADD COLUMN target_name       TEXT     NOT NULL DEFAULT '',
    ADD COLUMN valid_until       DATE,
    ADD COLUMN approvals_needed  SMALLINT NOT NULL DEFAULT 1 CHECK (approvals_needed BETWEEN 1 AND 3),
    ADD COLUMN conflict          TEXT     NOT NULL DEFAULT '',
    ADD CONSTRAINT requests_target CHECK (num_nonnulls(catalog_id, role_id) <= 1);
UPDATE requests r SET target_name = c.title FROM catalog c WHERE c.id = r.catalog_id;
ALTER TABLE requests DROP CONSTRAINT requests_status_check;
ALTER TABLE requests ADD CONSTRAINT requests_status_check CHECK (status IN ('open', 'approved', 'rejected', 'withdrawn'));

-- Freigaben je Antrag; bei hohem Risiko braucht es zwei verschiedene Personen.
CREATE TABLE request_approvals (
    request_id  BIGINT      NOT NULL REFERENCES requests (id) ON DELETE CASCADE,
    account_id  BIGINT      NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    name        TEXT        NOT NULL,
    at          TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (request_id, account_id)
);

-- ------------------------------------------------------------------ Rezertifizierung

CREATE TABLE reviews (
    id               BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    area_id          BIGINT      NOT NULL REFERENCES areas (id),
    title            TEXT        NOT NULL,
    due_date         DATE        NOT NULL,
    created_by_name  TEXT        NOT NULL,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now(),
    closed_at        TIMESTAMPTZ,
    closed_by_name   TEXT        NOT NULL DEFAULT ''
);

CREATE TABLE review_items (
    id               BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    review_id        BIGINT      NOT NULL REFERENCES reviews (id) ON DELETE CASCADE,
    person_id        BIGINT      NOT NULL REFERENCES persons (id) ON DELETE CASCADE,
    catalog_id       BIGINT      REFERENCES catalog (id),
    role_id          BIGINT      REFERENCES roles (id) ON DELETE SET NULL,
    is_role          BOOLEAN     NOT NULL DEFAULT false,
    what             TEXT        NOT NULL,
    source           TEXT        NOT NULL,
    decision         TEXT        CHECK (decision IN ('keep', 'revoke')),
    note             TEXT        NOT NULL DEFAULT '',
    decided_by_name  TEXT        NOT NULL DEFAULT '',
    decided_at       TIMESTAMPTZ,
    CHECK (num_nonnulls(catalog_id, role_id) <= 1)
);
CREATE INDEX review_items_review ON review_items (review_id);

-- ------------------------------------------------------------------ Row-Level Security

ALTER TABLE person_roles ENABLE ROW LEVEL SECURITY;
ALTER TABLE person_roles FORCE ROW LEVEL SECURITY;
CREATE POLICY person_roles_visible ON person_roles
    USING (person_id IN (SELECT id FROM persons))
    WITH CHECK (person_id IN (SELECT id FROM persons));

ALTER TABLE request_approvals ENABLE ROW LEVEL SECURITY;
ALTER TABLE request_approvals FORCE ROW LEVEL SECURITY;
CREATE POLICY request_approvals_visible ON request_approvals
    USING (request_id IN (SELECT id FROM requests))
    WITH CHECK (request_id IN (SELECT id FROM requests));

ALTER TABLE review_items ENABLE ROW LEVEL SECURITY;
ALTER TABLE review_items FORCE ROW LEVEL SECURITY;
CREATE POLICY review_items_visible ON review_items
    USING (person_id IN (SELECT id FROM persons))
    WITH CHECK (person_id IN (SELECT id FROM persons));
