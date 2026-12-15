-- Anbindung und Nachweise: Umsetzungsaufgaben (Soll → wirksam), Konnektoren über einen Agenten,
-- Ticketsystem, Abgleich mit AD, Entra ID, Dateiservern und Exchange, verwaiste Konten,
-- wiederkehrende Rezertifizierung, Löschfristen, Zusatzstufen, Sitzungen, Darstellung am Konto,
-- Anmeldung mit Microsoft und Passkeys.

SELECT set_config('bt.maintenance', 'on', true);

-- ------------------------------------------------------------------ Einstellungen

CREATE TABLE settings (
    key    TEXT PRIMARY KEY,
    value  TEXT NOT NULL
);
INSERT INTO settings (key, value) VALUES
    ('retention_months', '24'),          -- Personen so lange nach dem Austritt, dann anonymisiert
    ('audit_retention_months', '120'),   -- Protokoll zehn Jahre, danach ganze Monate gelöscht
    ('notification_retention_months', '12'),
    ('unused_days', '90');               -- ab dann gilt ein Recht als ungenutzt

-- ------------------------------------------------------------------ Zusatzstufen

-- Neben Sehen, Anfragen und Verwalten: Aufgaben ohne Einblick in alles andere.
-- reports: Berichte und Prüfbericht · review: Rezertifizieren · privacy: Auskunft und Löschfristen ·
-- audit: Protokoll durchsuchen und exportieren (gilt für das ganze Protokoll).
CREATE TABLE area_duties (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    area_id     BIGINT NOT NULL REFERENCES areas (id) ON DELETE CASCADE,
    account_id  BIGINT REFERENCES accounts (id) ON DELETE CASCADE,
    group_id    BIGINT REFERENCES groups (id) ON DELETE CASCADE,
    duty        TEXT   NOT NULL CHECK (duty IN ('reports', 'review', 'privacy', 'audit')),
    CHECK (num_nonnulls(account_id, group_id) = 1)
);
CREATE UNIQUE INDEX area_duties_account ON area_duties (area_id, account_id, duty) WHERE account_id IS NOT NULL;
CREATE UNIQUE INDEX area_duties_group ON area_duties (area_id, group_id, duty) WHERE group_id IS NOT NULL;

-- Sichtbare Bereiche wie bisher. Nur wenn eine Transaktion ausdrücklich eine Zusatzstufe nennt
-- (`bt.duty`, mehrere mit Komma), kommen deren Bereiche dazu. So öffnet eine Zusatzstufe nur die Seiten, für die sie gedacht ist.
CREATE OR REPLACE FUNCTION bt_visible_areas() RETURNS BIGINT[]
LANGUAGE sql STABLE AS $$
    WITH RECURSIVE me AS (
        SELECT NULLIF(current_setting('bt.account_id', true), '')::BIGINT AS id,
               NULLIF(current_setting('bt.duty', true), '') AS duty
    ),
    mine AS (
        SELECT m.group_id FROM group_members m, me WHERE m.account_id = me.id
    ),
    granted AS (
        SELECT g.area_id
        FROM area_grants g, me
        WHERE g.account_id = me.id OR g.group_id IN (SELECT group_id FROM mine)
        UNION
        SELECT d.area_id
        FROM area_duties d, me
        WHERE me.duty IS NOT NULL AND d.duty = ANY (string_to_array(me.duty, ','))
          AND (d.account_id = me.id OR d.group_id IN (SELECT group_id FROM mine))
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

-- ------------------------------------------------------------------ Konten, Sitzungen, Anmeldung

ALTER TABLE accounts
    ADD COLUMN theme        TEXT    NOT NULL DEFAULT 'system' CHECK (theme IN ('system', 'light', 'dark')),
    -- Anmeldung mit Microsoft: Objekt-ID (oid) im Mandanten; nur SSO heißt ohne eigenes Passwort.
    ADD COLUMN sso_subject  TEXT,
    ADD COLUMN sso_only     BOOLEAN NOT NULL DEFAULT false;
CREATE UNIQUE INDEX accounts_sso ON accounts (sso_subject) WHERE sso_subject IS NOT NULL;

-- Sitzungen bekommen eine Nummer zum Beenden (das Token bleibt geheim) und Angaben zum Gerät.
ALTER TABLE sessions
    ADD COLUMN id          BIGINT GENERATED ALWAYS AS IDENTITY,
    ADD COLUMN ip          TEXT NOT NULL DEFAULT '',
    ADD COLUMN user_agent  TEXT NOT NULL DEFAULT '',
    ADD COLUMN method      TEXT NOT NULL DEFAULT '';
CREATE UNIQUE INDEX sessions_id ON sessions (id);

-- Laufende Anmeldungen bei Microsoft: state, nonce und PKCE-Verifier, zehn Minuten gültig.
CREATE TABLE oidc_states (
    state_hash  TEXT        PRIMARY KEY,
    nonce       TEXT        NOT NULL,
    verifier    TEXT        NOT NULL,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Passkeys (WebAuthn). Gespeichert wird nur der öffentliche Schlüssel.
CREATE TABLE passkeys (
    id             BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account_id     BIGINT      NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    credential_id  BYTEA       NOT NULL,
    public_key     BYTEA       NOT NULL,
    algorithm      INTEGER     NOT NULL,
    sign_count     BIGINT      NOT NULL DEFAULT 0,
    name           TEXT        NOT NULL,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_used_at   TIMESTAMPTZ
);
CREATE UNIQUE INDEX passkeys_credential ON passkeys (credential_id);
CREATE INDEX passkeys_account ON passkeys (account_id);

-- Einmalige Herausforderungen für Passkeys, fünf Minuten gültig.
CREATE TABLE webauthn_challenges (
    challenge   TEXT        PRIMARY KEY,
    account_id  BIGINT      REFERENCES accounts (id) ON DELETE CASCADE,
    purpose     TEXT        NOT NULL CHECK (purpose IN ('register', 'login', 'mfa')),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- ------------------------------------------------------------------ Umsetzung: Soll → wirksam

-- Wer setzt um, je Zielsystem: Aufgabe für eine Kontogruppe, Ticket im Ticketsystem oder der Agent.
CREATE TABLE fulfil_routes (
    system    TEXT   PRIMARY KEY CHECK (system IN ('ad', 'files', 'entra', 'exchange', 'manual')),
    mode      TEXT   NOT NULL DEFAULT 'task' CHECK (mode IN ('task', 'ticket', 'agent')),
    group_id  BIGINT REFERENCES groups (id) ON DELETE SET NULL
);
INSERT INTO fulfil_routes (system) VALUES ('ad'), ('files'), ('entra'), ('exchange'), ('manual');

-- Technisches Ziel für die Anbindung, je Zielsystem:
-- ad: Gruppe (sAMAccountName) · entra: Gruppe (Anzeigename oder Objekt-ID) ·
-- files: AD-Gruppe, die den Ordner freigibt (der Pfad steht in tech) · exchange: postfach@domain:FullAccess|SendAs|SendOnBehalf.
-- Leer heißt: immer von Hand. Abweichende Umsetzende je Recht (z. B. ERP-Betreuung).
ALTER TABLE catalog
    ADD COLUMN target           TEXT   NOT NULL DEFAULT '',
    ADD COLUMN fulfil_group_id  BIGINT REFERENCES groups (id) ON DELETE SET NULL;

-- Was in den Zielsystemen tatsächlich umgesetzt ist. Bisherige Rechte gelten als umgesetzt.
CREATE TABLE grant_effective (
    person_id   BIGINT      NOT NULL REFERENCES persons (id) ON DELETE CASCADE,
    catalog_id  BIGINT      NOT NULL REFERENCES catalog (id),
    since       TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (person_id, catalog_id)
);
INSERT INTO grant_effective (person_id, catalog_id) SELECT DISTINCT person_id, catalog_id FROM person_grants;

-- Umsetzungsaufgaben. Name und Kennungen der Person stehen mit drin, damit Umsetzende ohne Einblick
-- in den Bereich arbeiten können; die Löschfristen anonymisieren sie mit. Aus dem Abgleich kann eine
-- Aufgabe auch ein Konto ohne Person betreffen (`login`).
CREATE TABLE tasks (
    id           BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    person_id    BIGINT      REFERENCES persons (id) ON DELETE CASCADE,
    catalog_id   BIGINT      REFERENCES catalog (id),
    change       TEXT        NOT NULL CHECK (change IN ('add', 'remove', 'disable')),
    login        TEXT        NOT NULL DEFAULT '',
    person_name  TEXT        NOT NULL,
    person_info  TEXT        NOT NULL DEFAULT '',
    title        TEXT        NOT NULL,
    system       TEXT        NOT NULL,
    tech         TEXT        NOT NULL DEFAULT '',
    target       TEXT        NOT NULL DEFAULT '',
    mode         TEXT        NOT NULL CHECK (mode IN ('task', 'ticket', 'agent')),
    group_id     BIGINT      REFERENCES groups (id) ON DELETE SET NULL,
    status       TEXT        NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'sent', 'done', 'failed', 'cancelled')),
    origin       TEXT        NOT NULL DEFAULT 'auto' CHECK (origin IN ('auto', 'drift')),
    reason       TEXT        NOT NULL DEFAULT '',
    ticket_ref   TEXT        NOT NULL DEFAULT '',
    ticket_url   TEXT        NOT NULL DEFAULT '',
    attempts     INTEGER     NOT NULL DEFAULT 0,
    note         TEXT        NOT NULL DEFAULT '',
    notified_at  TIMESTAMPTZ,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    done_at      TIMESTAMPTZ,
    done_by      TEXT        NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX tasks_one_open ON tasks (person_id, COALESCE(catalog_id, 0))
    WHERE status IN ('open', 'sent', 'failed') AND person_id IS NOT NULL;
CREATE UNIQUE INDEX tasks_one_open_login ON tasks (lower(login), COALESCE(catalog_id, 0))
    WHERE status IN ('open', 'sent', 'failed') AND person_id IS NULL;
CREATE INDEX tasks_status ON tasks (status, mode);
CREATE INDEX tasks_person ON tasks (person_id);

-- Gleicht Soll (person_grants) und wirksam (grant_effective) für eine Person und ein Recht ab:
-- fehlt etwas, entsteht eine Aufgabe; ist eine offene Aufgabe überholt, wird sie abgebrochen.
-- Mehrfacher Aufruf ändert nichts (z. B. wenn ein Recht über zwei Rollen gleichzeitig wegfällt).
-- Läuft mit den Rechten der Eigentümerrolle, damit sie unabhängig vom Konto alle Herkünfte sieht.
CREATE FUNCTION bt_fulfil(p BIGINT, c BIGINT) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public AS $$
DECLARE
    previous TEXT := COALESCE(current_setting('bt.maintenance', true), '');
    wanted   BOOLEAN;
    active   BOOLEAN;
    need     TEXT;
BEGIN
    PERFORM set_config('bt.maintenance', 'on', true);
    wanted := EXISTS (SELECT 1 FROM person_grants g JOIN persons pe ON pe.id = g.person_id
                      WHERE g.person_id = p AND g.catalog_id = c AND pe.left_at IS NULL);
    active := EXISTS (SELECT 1 FROM grant_effective WHERE person_id = p AND catalog_id = c);
    need := CASE WHEN wanted AND NOT active THEN 'add' WHEN active AND NOT wanted THEN 'remove' END;
    UPDATE tasks SET status = 'cancelled', note = 'nicht mehr nötig', updated_at = now(), done_at = now(), done_by = 'System'
     WHERE person_id = p AND catalog_id = c AND status IN ('open', 'sent', 'failed')
       AND origin = 'auto' AND change IS DISTINCT FROM need;
    IF need IS NOT NULL AND NOT EXISTS (
        SELECT 1 FROM tasks WHERE person_id = p AND catalog_id = c AND status IN ('open', 'sent', 'failed')) THEN
        INSERT INTO tasks (person_id, catalog_id, change, person_name, person_info, title, system, tech, target, mode, group_id)
        SELECT pe.id, ca.id, need, pe.name,
               concat_ws(' · ', NULLIF(pe.personnel_no, ''), NULLIF(pe.email, '')),
               ca.title, ca.system, ca.tech, ca.target,
               CASE WHEN r.mode = 'agent' AND ca.target = '' THEN 'task' ELSE COALESCE(r.mode, 'task') END,
               COALESCE(ca.fulfil_group_id, r.group_id)
        FROM persons pe CROSS JOIN catalog ca LEFT JOIN fulfil_routes r ON r.system = ca.system
        WHERE pe.id = p AND ca.id = c;
    END IF;
    PERFORM set_config('bt.maintenance', previous, true);
END
$$;

-- Jede Änderung an Rechten, egal auf welchem Weg (Antrag, Rolle, Befristung, Austritt, Rezertifizierung).
CREATE FUNCTION bt_grants_changed() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP = 'DELETE' THEN
        PERFORM bt_fulfil(OLD.person_id, OLD.catalog_id);
    ELSE
        PERFORM bt_fulfil(NEW.person_id, NEW.catalog_id);
    END IF;
    RETURN NULL;
END
$$;
CREATE TRIGGER person_grants_fulfil AFTER INSERT OR DELETE ON person_grants
    FOR EACH ROW EXECUTE FUNCTION bt_grants_changed();

-- Austritt: Konten im Verzeichnis sperren lassen.
CREATE FUNCTION bt_person_left() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public AS $$
BEGIN
    IF NEW.left_at IS NOT NULL AND OLD.left_at IS NULL THEN
        INSERT INTO tasks (person_id, catalog_id, change, person_name, person_info, title, system, mode, group_id)
        SELECT NEW.id, NULL, 'disable', NEW.name, concat_ws(' · ', NULLIF(NEW.personnel_no, ''), NULLIF(NEW.email, '')),
               'Konten sperren (Austritt)', 'ad', r.mode, r.group_id
        FROM fulfil_routes r WHERE r.system = 'ad'
        ON CONFLICT DO NOTHING;
    END IF;
    RETURN NULL;
END
$$;
CREATE TRIGGER persons_left AFTER UPDATE OF left_at ON persons
    FOR EACH ROW EXECUTE FUNCTION bt_person_left();

-- ------------------------------------------------------------------ Konnektoren (Agent)

-- Ein Agent läuft im Firmennetz (Windows mit RSAT bzw. Graph) und meldet sich mit einem eigenen Schlüssel.
-- Riegel selbst bekommt keine Zugangsdaten für Verzeichnis, Dateiserver oder Exchange.
CREATE TABLE connectors (
    id                BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    name              TEXT        NOT NULL,
    token_hash        TEXT        NOT NULL,
    -- Darf der Agent genehmigte Änderungen selbst umsetzen? Sonst liest er nur.
    writes            BOOLEAN     NOT NULL DEFAULT false,
    systems           TEXT[]      NOT NULL DEFAULT '{}',
    active            BOOLEAN     NOT NULL DEFAULT true,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now(),
    last_seen_at      TIMESTAMPTZ,
    last_snapshot_at  TIMESTAMPTZ,
    host              TEXT        NOT NULL DEFAULT '',
    agent_version     TEXT        NOT NULL DEFAULT '',
    last_error        TEXT        NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX connectors_name ON connectors (lower(name));
CREATE UNIQUE INDEX connectors_token ON connectors (token_hash);

-- Welche Systeme zuletzt vollständig gemeldet wurden. Nur für sie wird „fehlt im Zielsystem“ berechnet.
CREATE TABLE snapshot_systems (
    system        TEXT        PRIMARY KEY CHECK (system IN ('ad', 'entra', 'files', 'exchange')),
    connector_id  BIGINT      NOT NULL REFERENCES connectors (id) ON DELETE CASCADE,
    at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    counts        TEXT        NOT NULL DEFAULT ''
);

CREATE TABLE directory_accounts (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    connector_id  BIGINT      NOT NULL REFERENCES connectors (id) ON DELETE CASCADE,
    system        TEXT        NOT NULL CHECK (system IN ('ad', 'entra')),
    ext_id        TEXT        NOT NULL,
    login         TEXT        NOT NULL,
    display_name  TEXT        NOT NULL DEFAULT '',
    mail          TEXT        NOT NULL DEFAULT '',
    employee_id   TEXT        NOT NULL DEFAULT '',
    enabled       BOOLEAN     NOT NULL DEFAULT true,
    last_logon    TIMESTAMPTZ,
    created       TIMESTAMPTZ,
    person_id     BIGINT      REFERENCES persons (id) ON DELETE SET NULL,
    match         TEXT        NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX directory_accounts_ext ON directory_accounts (system, ext_id);
CREATE INDEX directory_accounts_login ON directory_accounts (system, lower(login));
CREATE INDEX directory_accounts_person ON directory_accounts (person_id);

-- Zuordnung von Hand: Konto gehört zu einer Person, oder bewusst ohne Person (z. B. Dienstkonto).
CREATE TABLE directory_links (
    system     TEXT        NOT NULL,
    login      TEXT        NOT NULL,
    person_id  BIGINT      REFERENCES persons (id) ON DELETE CASCADE,
    note       TEXT        NOT NULL DEFAULT '',
    by_name    TEXT        NOT NULL,
    at         TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (system, login)
);

CREATE TABLE directory_members (
    system      TEXT        NOT NULL CHECK (system IN ('ad', 'entra')),
    group_name  TEXT        NOT NULL,
    login       TEXT        NOT NULL,
    last_used   TIMESTAMPTZ,
    PRIMARY KEY (system, group_name, login)
);
CREATE INDEX directory_members_group ON directory_members (system, lower(group_name));

CREATE TABLE file_acls (
    id         BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    path       TEXT    NOT NULL,
    identity   TEXT    NOT NULL,
    sid        TEXT    NOT NULL DEFAULT '',
    kind       TEXT    NOT NULL CHECK (kind IN ('group', 'user', 'everyone', 'orphan', 'builtin')),
    rights     TEXT    NOT NULL,
    inherited  BOOLEAN NOT NULL DEFAULT false,
    deny       BOOLEAN NOT NULL DEFAULT false
);
CREATE INDEX file_acls_path ON file_acls (lower(path));

CREATE TABLE mailbox_perms (
    mailbox  TEXT NOT NULL,
    login    TEXT NOT NULL,
    "right"  TEXT NOT NULL CHECK ("right" IN ('FullAccess', 'SendAs', 'SendOnBehalf')),
    PRIMARY KEY (mailbox, login, "right")
);

-- Abweichungen aus dem Abgleich. Ausnahmen bleiben über neue Läufe hinweg bestehen (Schlüssel).
ALTER TABLE drifts
    ADD COLUMN origin           TEXT   NOT NULL DEFAULT 'manual' CHECK (origin IN ('manual', 'connector')),
    ADD COLUMN key              TEXT,
    ADD COLUMN kind             TEXT   NOT NULL DEFAULT '',
    ADD COLUMN catalog_id       BIGINT REFERENCES catalog (id),
    ADD COLUMN login            TEXT   NOT NULL DEFAULT '',
    ADD COLUMN system           TEXT   NOT NULL DEFAULT '',
    ADD COLUMN resolution_kind  TEXT   NOT NULL DEFAULT '',
    ADD COLUMN found_at         TIMESTAMPTZ NOT NULL DEFAULT now();
CREATE UNIQUE INDEX drifts_key_open ON drifts (key) WHERE key IS NOT NULL AND resolved_at IS NULL;
CREATE INDEX drifts_key ON drifts (key) WHERE key IS NOT NULL;

-- Ordnet Verzeichniskonten Personen zu: von Hand, sonst über Personalnummer (employeeID), sonst E-Mail.
CREATE FUNCTION bt_match_directory() RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public AS $$
DECLARE
    previous TEXT := COALESCE(current_setting('bt.maintenance', true), '');
BEGIN
    PERFORM set_config('bt.maintenance', 'on', true);
    UPDATE directory_accounts d SET person_id = NULL, match = '';
    UPDATE directory_accounts d SET person_id = l.person_id, match = CASE WHEN l.person_id IS NULL THEN 'ohne Person' ELSE 'von Hand' END
      FROM directory_links l WHERE l.system = d.system AND lower(l.login) = lower(d.login);
    UPDATE directory_accounts d SET person_id = p.id, match = 'Personalnummer'
      FROM persons p WHERE d.match = '' AND d.employee_id <> '' AND p.personnel_no = d.employee_id;
    UPDATE directory_accounts d SET person_id = p.id, match = 'E-Mail'
      FROM persons p WHERE d.match = '' AND d.mail <> '' AND lower(p.email) = lower(d.mail)
       AND p.id = (SELECT min(x.id) FROM persons x WHERE lower(x.email) = lower(d.mail));
    PERFORM set_config('bt.maintenance', previous, true);
END
$$;

-- Berechnet die Abweichungen des Abgleichs neu. Ist ohne Soll, wirksames Soll ohne Ist und
-- Auffälligkeiten in den Ordnerrechten. Laufende Aufgaben erklären eine Abweichung und zählen nicht.
CREATE FUNCTION bt_refresh_drifts() RETURNS INTEGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public AS $$
DECLARE
    previous TEXT := COALESCE(current_setting('bt.maintenance', true), '');
    root     BIGINT;
    total    INTEGER;
BEGIN
    PERFORM set_config('bt.maintenance', 'on', true);
    SELECT id INTO root FROM areas WHERE parent_id IS NULL ORDER BY id LIMIT 1;
    DELETE FROM drifts WHERE origin = 'connector' AND resolved_at IS NULL;

    -- Gruppen in AD und Entra ID: Mitglied, aber kein Recht in Riegel.
    INSERT INTO drifts (area_id, person_id, object, who, since, finding, tone, origin, key, kind, catalog_id, login, system)
    SELECT DISTINCT ON (k.key) COALESCE(p.area_id, root), p.id, c.target, COALESCE(p.name, NULLIF(da.display_name, ''), m.login),
           COALESCE(to_char(m.last_used, 'DD.MM.YYYY'), '–'),
           CASE WHEN p.id IS NULL THEN 'Konto ohne Person in Riegel ist Mitglied' ELSE 'im Zielsystem, aber nicht in Riegel' END,
           CASE WHEN c.risk = 'high' THEN 'bad' ELSE 'warn' END, 'connector', k.key, 'extra', c.id, m.login, m.system
    FROM catalog c
    JOIN directory_members m ON m.system = CASE c.system WHEN 'files' THEN 'ad' ELSE c.system END
                            AND lower(m.group_name) = lower(c.target)
    LEFT JOIN directory_accounts da ON da.system = m.system AND lower(da.login) = lower(m.login)
    LEFT JOIN persons p ON p.id = da.person_id
    CROSS JOIN LATERAL (SELECT 'extra:' || c.id || ':' || lower(m.login) AS key) k
    WHERE c.target <> '' AND c.system IN ('ad', 'entra', 'files') AND da.match IS DISTINCT FROM 'ohne Person'
      AND NOT EXISTS (SELECT 1 FROM person_grants g WHERE g.person_id = p.id AND g.catalog_id = c.id)
      AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.catalog_id = c.id AND t.status IN ('open', 'sent', 'failed')
                      AND (t.person_id = p.id OR (t.person_id IS NULL AND lower(t.login) = lower(m.login))))
      AND NOT EXISTS (SELECT 1 FROM drifts x WHERE x.key = k.key AND x.resolution_kind = 'exception');

    -- Gruppen: in Riegel wirksam, im Zielsystem fehlt die Mitgliedschaft (nur gemeldete Systeme).
    INSERT INTO drifts (area_id, person_id, object, who, since, finding, tone, origin, key, kind, catalog_id, login, system)
    SELECT DISTINCT ON (k.key) p.area_id, p.id, c.target, p.name, to_char(e.since, 'DD.MM.YYYY'),
           'in Riegel wirksam, fehlt im Zielsystem', 'warn', 'connector', k.key, 'missing', c.id, da.login, da.system
    FROM grant_effective e
    JOIN persons p ON p.id = e.person_id AND p.left_at IS NULL
    JOIN catalog c ON c.id = e.catalog_id AND c.target <> '' AND c.system IN ('ad', 'entra', 'files')
    JOIN snapshot_systems s ON s.system = CASE c.system WHEN 'files' THEN 'ad' ELSE c.system END
    JOIN directory_accounts da ON da.person_id = p.id AND da.system = s.system
    CROSS JOIN LATERAL (SELECT 'missing:' || c.id || ':' || p.id AS key) k
    WHERE NOT EXISTS (SELECT 1 FROM directory_members m JOIN directory_accounts x ON x.system = m.system AND lower(x.login) = lower(m.login)
                      WHERE m.system = s.system AND lower(m.group_name) = lower(c.target) AND x.person_id = p.id)
      AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.person_id = p.id AND t.catalog_id = c.id AND t.status IN ('open', 'sent', 'failed'))
      AND NOT EXISTS (SELECT 1 FROM drifts x WHERE x.key = k.key AND x.resolution_kind = 'exception');

    -- Postfächer: Berechtigung ohne Recht in Riegel.
    INSERT INTO drifts (area_id, person_id, object, who, since, finding, tone, origin, key, kind, catalog_id, login, system)
    SELECT DISTINCT ON (k.key) COALESCE(p.area_id, root), p.id, mp.mailbox || ' · ' || mp."right", COALESCE(p.name, mp.login), '–',
           CASE WHEN p.id IS NULL THEN 'Postfachrecht für ein Konto ohne Person' ELSE 'Postfachrecht ohne Recht in Riegel' END,
           'warn', 'connector', k.key, 'extra', c.id, mp.login, 'exchange'
    FROM mailbox_perms mp
    JOIN catalog c ON c.system = 'exchange' AND lower(c.target) = lower(mp.mailbox || ':' || mp."right")
    LEFT JOIN directory_accounts da ON da.system = 'entra' AND lower(da.login) = lower(mp.login)
    LEFT JOIN persons p ON p.id = COALESCE(da.person_id, (SELECT min(x.id) FROM persons x WHERE lower(x.email) = lower(mp.login)))
    CROSS JOIN LATERAL (SELECT 'extra:' || c.id || ':' || lower(mp.login) AS key) k
    WHERE NOT EXISTS (SELECT 1 FROM person_grants g WHERE g.person_id = p.id AND g.catalog_id = c.id)
      AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.catalog_id = c.id AND t.status IN ('open', 'sent', 'failed')
                      AND (t.person_id = p.id OR (t.person_id IS NULL AND lower(t.login) = lower(mp.login))))
      AND NOT EXISTS (SELECT 1 FROM drifts x WHERE x.key = k.key AND x.resolution_kind = 'exception');

    -- Postfächer: in Riegel wirksam, in Exchange fehlt die Berechtigung.
    INSERT INTO drifts (area_id, person_id, object, who, since, finding, tone, origin, key, kind, catalog_id, login, system)
    SELECT DISTINCT ON (k.key) p.area_id, p.id, c.target, p.name, to_char(e.since, 'DD.MM.YYYY'),
           'in Riegel wirksam, fehlt in Exchange', 'warn', 'connector', k.key, 'missing', c.id, p.email, 'exchange'
    FROM grant_effective e
    JOIN persons p ON p.id = e.person_id AND p.left_at IS NULL
    JOIN catalog c ON c.id = e.catalog_id AND c.system = 'exchange' AND c.target LIKE '%:%'
    JOIN snapshot_systems s ON s.system = 'exchange'
    CROSS JOIN LATERAL (SELECT 'missing:' || c.id || ':' || p.id AS key) k
    WHERE NOT EXISTS (
            SELECT 1 FROM mailbox_perms mp
            LEFT JOIN directory_accounts da ON da.system = 'entra' AND lower(da.login) = lower(mp.login)
            WHERE lower(mp.mailbox || ':' || mp."right") = lower(c.target)
              AND (da.person_id = p.id OR lower(mp.login) = lower(p.email)))
      AND NOT EXISTS (SELECT 1 FROM tasks t WHERE t.person_id = p.id AND t.catalog_id = c.id AND t.status IN ('open', 'sent', 'failed'))
      AND NOT EXISTS (SELECT 1 FROM drifts x WHERE x.key = k.key AND x.resolution_kind = 'exception');

    -- Ordnerrechte: Benutzer direkt in der ACL, „Jeder“ und ähnliche, verwaiste SIDs, fehlende Soll-Gruppe.
    INSERT INTO drifts (area_id, person_id, object, who, since, finding, tone, origin, key, kind, login, system)
    SELECT DISTINCT ON (k.key) root, NULL, f.path, f.identity, '–',
           CASE f.kind WHEN 'user' THEN 'Benutzer direkt in der ACL (' || f.rights || ')'
                       WHEN 'everyone' THEN '„' || f.identity || '“ hat ' || f.rights
                       ELSE 'verwaiste SID in der ACL' END,
           CASE f.kind WHEN 'everyone' THEN 'bad' WHEN 'user' THEN 'warn' ELSE 'neutral' END,
           'connector', k.key, 'acl_' || f.kind, f.identity, 'files'
    FROM file_acls f
    CROSS JOIN LATERAL (SELECT 'acl:' || lower(f.path) || ':' || lower(COALESCE(NULLIF(f.sid, ''), f.identity)) AS key) k
    WHERE NOT f.inherited AND NOT f.deny AND f.kind IN ('user', 'everyone', 'orphan')
      AND NOT EXISTS (SELECT 1 FROM drifts x WHERE x.key = k.key AND x.resolution_kind = 'exception');

    INSERT INTO drifts (area_id, person_id, object, who, since, finding, tone, origin, key, kind, catalog_id, login, system)
    SELECT DISTINCT ON (k.key) root, NULL, c.tech, c.target, '–', 'Soll-Gruppe fehlt in der ACL des Ordners', 'warn',
           'connector', k.key, 'acl_missing', c.id, c.target, 'files'
    FROM catalog c
    CROSS JOIN LATERAL (SELECT 'aclmissing:' || c.id AS key) k
    WHERE c.system = 'files' AND c.target <> '' AND c.active
      AND EXISTS (SELECT 1 FROM file_acls f WHERE lower(f.path) = lower(c.tech))
      AND NOT EXISTS (SELECT 1 FROM file_acls f WHERE lower(f.path) = lower(c.tech)
                      AND (lower(f.identity) = lower(c.target)
                           OR right(lower(f.identity), length(c.target) + 1) = '\' || lower(c.target)))
      AND NOT EXISTS (SELECT 1 FROM drifts x WHERE x.key = k.key AND x.resolution_kind = 'exception');

    SELECT COUNT(*) INTO total FROM drifts WHERE origin = 'connector' AND resolved_at IS NULL;
    PERFORM set_config('bt.maintenance', previous, true);
    RETURN total;
END
$$;

-- ------------------------------------------------------------------ Rezertifizierung: wiederkehrend, mit Prüfenden

CREATE TABLE review_schedules (
    id               BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    area_id          BIGINT      NOT NULL REFERENCES areas (id) ON DELETE CASCADE,
    title            TEXT        NOT NULL,
    every_months     INTEGER     NOT NULL CHECK (every_months IN (3, 6, 12)),
    next_start       DATE        NOT NULL,
    days             INTEGER     NOT NULL DEFAULT 21 CHECK (days BETWEEN 7 AND 90),
    -- Wer prüft: Verwalten im Bereich, die Vorgesetzten der Person oder der Owner des Rechts bzw. der Rolle.
    reviewer         TEXT        NOT NULL DEFAULT 'area' CHECK (reviewer IN ('area', 'manager', 'owner')),
    active           BOOLEAN     NOT NULL DEFAULT true,
    created_by_name  TEXT        NOT NULL,
    created_at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

ALTER TABLE reviews
    ADD COLUMN schedule_id  BIGINT REFERENCES review_schedules (id) ON DELETE SET NULL,
    ADD COLUMN reviewer     TEXT   NOT NULL DEFAULT 'area' CHECK (reviewer IN ('area', 'manager', 'owner'));
ALTER TABLE review_items
    ADD COLUMN reviewer_id    BIGINT REFERENCES accounts (id) ON DELETE SET NULL,
    ADD COLUMN reviewer_name  TEXT   NOT NULL DEFAULT '';

-- ------------------------------------------------------------------ Löschfristen

ALTER TABLE persons ADD COLUMN anonymized_at TIMESTAMPTZ;

-- Ältere Protokollmonate werden nach der Frist gelöscht. Damit die Kette prüfbar bleibt, merkt sich
-- der Anker den letzten gelöschten Eintrag; die Prüfung beginnt dort.
CREATE TABLE audit_anchor (
    id       INTEGER     PRIMARY KEY CHECK (id = 1),
    last_id  BIGINT      NOT NULL,
    hash     TEXT        NOT NULL,
    at       TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Für die Suche im Protokoll.
CREATE INDEX audit_at ON audit (at);
