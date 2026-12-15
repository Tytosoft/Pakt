-- Runde 7: Einstellungen im Programm, Einrichtung beim ersten Start, Beispieldaten entfernen, Agent mit
-- Einmal-Code, Struktur aus dem Verzeichnis, Zugriffspfade auf Ordnern, Weitergabe in der
-- Rezertifizierung, gespeicherte Ansichten, Release-Kanäle. Nur Erweiterungen (siehe db.rs).

SELECT set_config('bt.maintenance', 'on', true);

-- ------------------------------------------------------------------ Einstellungen im Programm

-- Je Abschnitt (mail, teams, ticket, microsoft, fristen) die ganze Einstellung; gibt es die Zeile, gilt
-- sie statt der Umgebungsvariablen. Geheimnisse liegen verschlüsselt (XChaCha20-Poly1305, an den
-- Abschnitt gebunden) in `secrets`, nie in `data`.
CREATE TABLE config_sections (
    section     TEXT        PRIMARY KEY,
    data        JSONB       NOT NULL DEFAULT '{}',
    secrets     BYTEA,
    updated_by  TEXT        NOT NULL DEFAULT '',
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

INSERT INTO settings (key, value) VALUES
    ('update_channel', 'stable'),
    -- Einmal-Code für den Einrichtungsassistenten (nur der Hash), leer = keine Einrichtung offen.
    ('setup_code', ''),
    ('setup_dismissed', '0')
ON CONFLICT (key) DO NOTHING;

-- Anmeldung mit Microsoft ändern: ein falscher Aussteller könnte fremde Konten übernehmen, daher vier Augen.
ALTER TABLE admin_changes DROP CONSTRAINT IF EXISTS admin_changes_kind_check;
ALTER TABLE admin_changes ADD CONSTRAINT admin_changes_kind_check
    CHECK (kind IN ('make_admin', 'revoke_admin', 'mfa_off', 'passkey_off', 'retention', 'sso'));

-- Noch das erste, vergebene Passwort? (Für die Selbstprüfung vor dem Go-live.)
ALTER TABLE accounts ADD COLUMN initial_password BOOLEAN NOT NULL DEFAULT false;

-- ------------------------------------------------------------------ Agent mit Einmal-Code

CREATE TABLE connector_enrollments (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    connector_id  BIGINT      NOT NULL REFERENCES connectors (id) ON DELETE CASCADE,
    code_hash     TEXT        NOT NULL UNIQUE,
    created_by    TEXT        NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at    TIMESTAMPTZ NOT NULL DEFAULT now() + interval '24 hours',
    used_at       TIMESTAMPTZ,
    used_from     TEXT        NOT NULL DEFAULT ''
);
CREATE INDEX connector_enrollments_connector ON connector_enrollments (connector_id);

-- ------------------------------------------------------------------ Struktur aus dem Verzeichnis

ALTER TABLE directory_accounts
    -- Pfad der Organisationseinheit von oben nach unten, z. B. „Firma/Vertrieb/Innendienst“.
    ADD COLUMN ou             TEXT NOT NULL DEFAULT '',
    ADD COLUMN department     TEXT NOT NULL DEFAULT '',
    ADD COLUMN job_title      TEXT NOT NULL DEFAULT '',
    ADD COLUMN manager_login  TEXT NOT NULL DEFAULT '';

CREATE TABLE directory_groups (
    system       TEXT NOT NULL CHECK (system IN ('ad', 'entra')),
    name         TEXT NOT NULL,
    description  TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (system, name)
);

-- Gruppe in Gruppe (AGDLP): für die Zugriffspfade auf Ordnern.
CREATE TABLE directory_nesting (
    system        TEXT NOT NULL CHECK (system IN ('ad', 'entra')),
    group_name    TEXT NOT NULL,
    member_group  TEXT NOT NULL,
    PRIMARY KEY (system, group_name, member_group)
);
CREATE INDEX directory_nesting_group ON directory_nesting (system, lower(group_name));

-- ------------------------------------------------------------------ Rezertifizierung

-- „Weiß nicht“: Eintrag an die nächste passende Person weitergegeben (höchstens dreimal).
ALTER TABLE review_items
    ADD COLUMN forwards      SMALLINT NOT NULL DEFAULT 0,
    ADD COLUMN forwarded_by  TEXT     NOT NULL DEFAULT '',
    ADD COLUMN forward_note  TEXT     NOT NULL DEFAULT '';

-- ------------------------------------------------------------------ Gespeicherte Ansichten

-- Nur Filterwerte, keine Daten: wer eine geteilte Ansicht öffnet, sieht sie mit den eigenen Rechten.
CREATE TABLE saved_views (
    id          BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account_id  BIGINT      NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    page        TEXT        NOT NULL,
    name        TEXT        NOT NULL,
    filters     JSONB       NOT NULL DEFAULT '{}',
    -- privat, für eine Kontogruppe oder für alle
    shared      TEXT        NOT NULL DEFAULT 'private' CHECK (shared IN ('private', 'group', 'all')),
    group_id    BIGINT      REFERENCES groups (id) ON DELETE CASCADE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    CHECK ((shared = 'group') = (group_id IS NOT NULL))
);
CREATE UNIQUE INDEX saved_views_name ON saved_views (account_id, page, lower(name));
CREATE INDEX saved_views_page ON saved_views (page);

-- ------------------------------------------------------------------ Beispieldaten

-- Was die Beispieldaten angelegt haben. Nur das lässt sich mit bt_remove_demo() wieder entfernen.
CREATE TABLE demo_objects (
    kind       TEXT   NOT NULL CHECK (kind IN ('person', 'account', 'group', 'area', 'catalog', 'role', 'connector',
                                               'asset', 'template', 'review', 'schedule')),
    object_id  BIGINT NOT NULL,
    PRIMARY KEY (kind, object_id)
);

-- Installationen, die mit Beispieldaten gestartet sind, bevor es diese Tabelle gab: über die bekannten Namen.
DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM audit WHERE action = 'beispieldaten') THEN
        INSERT INTO demo_objects SELECT 'person', id FROM persons
            WHERE email IN ('a.becker@example.com', 'j.weber@example.com', 's.nowak@example.com', 'l.hoffmann@example.com',
                            'm.schulz@example.com', 't.roth@example.com', 'c.graf@example.com', 't.kraemer@example.com',
                            'm.fuchs@example.com', 'p.lang@example.com', 'e.kaya@example.com', 'l.brandt@example.com',
                            'b.seidel@agentur.example') OR (name = 'svc-scan' AND personnel_no = 'T-3001');
        INSERT INTO demo_objects SELECT 'account', id FROM accounts
            WHERE username IN ('m.fuchs', 't.kraemer', 'p.lang', 'c.graf', 'e.kaya', 'personal', 'pruefer', 'datenschutz');
        INSERT INTO demo_objects SELECT 'group', id FROM groups
            WHERE name IN ('Führungskräfte', 'Keyuser Vertrieb GmbH', 'Personalabteilung', 'Prüfer', 'IT-Betrieb', 'ERP-Betreuung');
        INSERT INTO demo_objects
            WITH RECURSIVE tree AS (
                SELECT id FROM areas WHERE name = 'Beispiel Holding' AND parent_id IS NULL
                UNION ALL SELECT a.id FROM areas a JOIN tree t ON a.parent_id = t.id
                WHERE a.name IN ('Beispiel Vertrieb GmbH', 'Beispiel Logistik GmbH', 'Vertrieb', 'Marketing', 'Einkauf', 'Buchhaltung', 'IT'))
            SELECT 'area', id FROM tree;
        INSERT INTO demo_objects SELECT 'catalog', id FROM catalog
            WHERE title ~ '^(Ordner|Team) (Vertrieb|Buchhaltung|Marketing|Einkauf|IT)(, ändern)?$'
               OR title ~ '^ERP · (Aufträge erfassen|Buchungen erfassen|Bestellungen anlegen|Artikeltexte pflegen|Lesezugriff|Bestellungen freigeben|Zahlungen freigeben)$'
               OR title IN ('Webshop, Administrator', 'Ordner Allgemein, lesen', 'Lizenz Microsoft 365 E3', 'Ordner Marketing, lesen',
                            'Postfach angebote@, senden als', 'Ordner Finanzen, ändern', 'Team Messe', 'CRM, Benutzer');
        INSERT INTO demo_objects SELECT 'role', id FROM roles
            WHERE name IN ('Basisrolle', 'Rolle Vertrieb', 'Rolle Buchhaltung', 'Rolle Marketing', 'Rolle Einkauf', 'Rolle IT', 'Innendienst', 'Messeteam');
        INSERT INTO demo_objects SELECT 'connector', id FROM connectors WHERE name = 'Agent srv-mgmt01 (Beispiel)';
        INSERT INTO demo_objects SELECT 'asset', id FROM assets
            WHERE label IN ('Schlüssel Lager 1', 'Schlüssel Büro 2.14', 'Karte 0815', 'Karte 0816', 'Laptop NB-0042', 'Diensthandy H-17');
        INSERT INTO demo_objects SELECT 'template', id FROM checklist_templates
            WHERE title IN ('Laptop und Zugänge vorbereiten', 'Zutrittskarte ausgeben', 'Einarbeitungsplan besprechen', 'Sicherheitsunterweisung',
                            'Abschlussgespräch', 'Postfach-Weiterleitung einrichten', 'Laptop und Handy zurücknehmen');
        INSERT INTO demo_objects SELECT 'review', id FROM reviews WHERE title = 'Rezertifizierung Q4 · Beispiel Vertrieb GmbH';
        INSERT INTO demo_objects SELECT 'schedule', id FROM review_schedules WHERE title = 'Halbjährliche Rezertifizierung Vertrieb GmbH';
    END IF;
END
$$;

-- Entfernt die Beispieldaten in einem Schritt. Was an echten Daten hängt (z. B. ein Recht, das eine echte
-- Person hat, oder ein Bereich mit echten Personen), bleibt stehen und wird gemeldet. Das Protokoll bleibt.
-- `keep_account`: das Konto, das gerade entfernt, löscht sich nicht selbst.
-- Läuft mit den Rechten der Eigentümerrolle, weil die Betriebsrolle Personen nicht löschen darf.
CREATE FUNCTION bt_remove_demo(keep_account BIGINT) RETURNS JSONB
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public AS $$
DECLARE
    previous TEXT := COALESCE(current_setting('bt.maintenance', true), '');
    removed  JSONB := '{}';
    kept     JSONB := '[]';
    n        BIGINT;
    r        RECORD;
BEGIN
    PERFORM set_config('bt.maintenance', 'on', true);

    -- Aufgaben, wirksame Rechte und Abweichungen zuerst, damit beim Entziehen keine neuen Aufgaben entstehen.
    DELETE FROM tasks WHERE person_id IN (SELECT object_id FROM demo_objects WHERE kind = 'person')
        OR (person_id IS NULL AND catalog_id IN (SELECT object_id FROM demo_objects WHERE kind = 'catalog'));
    DELETE FROM grant_effective WHERE person_id IN (SELECT object_id FROM demo_objects WHERE kind = 'person');
    DELETE FROM drifts WHERE person_id IN (SELECT object_id FROM demo_objects WHERE kind = 'person')
        OR area_id IN (SELECT object_id FROM demo_objects WHERE kind = 'area')
        OR catalog_id IN (SELECT object_id FROM demo_objects WHERE kind = 'catalog');
    DELETE FROM reviews WHERE id IN (SELECT object_id FROM demo_objects WHERE kind = 'review');
    GET DIAGNOSTICS n = ROW_COUNT;
    removed := removed || jsonb_build_object('review', n);
    DELETE FROM review_schedules WHERE id IN (SELECT object_id FROM demo_objects WHERE kind = 'schedule');
    GET DIAGNOSTICS n = ROW_COUNT;
    removed := removed || jsonb_build_object('schedule', n);

    -- Momentaufnahme des Beispiel-Agenten.
    IF EXISTS (SELECT 1 FROM snapshot_systems s JOIN demo_objects d ON d.kind = 'connector' AND d.object_id = s.connector_id) THEN
        DELETE FROM directory_members WHERE system IN (SELECT s.system FROM snapshot_systems s JOIN demo_objects d ON d.kind = 'connector' AND d.object_id = s.connector_id);
        DELETE FROM directory_groups WHERE system IN (SELECT s.system FROM snapshot_systems s JOIN demo_objects d ON d.kind = 'connector' AND d.object_id = s.connector_id);
        DELETE FROM directory_nesting WHERE system IN (SELECT s.system FROM snapshot_systems s JOIN demo_objects d ON d.kind = 'connector' AND d.object_id = s.connector_id);
        IF EXISTS (SELECT 1 FROM snapshot_systems s JOIN demo_objects d ON d.kind = 'connector' AND d.object_id = s.connector_id WHERE s.system = 'files') THEN
            DELETE FROM file_acls;
        END IF;
        IF EXISTS (SELECT 1 FROM snapshot_systems s JOIN demo_objects d ON d.kind = 'connector' AND d.object_id = s.connector_id WHERE s.system = 'exchange') THEN
            DELETE FROM mailbox_perms;
        END IF;
    END IF;
    DELETE FROM directory_links WHERE by_name = 'Beispieldaten';
    DELETE FROM connectors WHERE id IN (SELECT object_id FROM demo_objects WHERE kind = 'connector');
    GET DIAGNOSTICS n = ROW_COUNT;
    removed := removed || jsonb_build_object('connector', n);

    -- Personen mit allem, was an ihnen hängt (Rechte, Rollen, Anträge, Checklisten, Ausgaben).
    DELETE FROM person_grants WHERE person_id IN (SELECT object_id FROM demo_objects WHERE kind = 'person');
    DELETE FROM tasks WHERE person_id IN (SELECT object_id FROM demo_objects WHERE kind = 'person');
    DELETE FROM persons WHERE id IN (SELECT object_id FROM demo_objects WHERE kind = 'person');
    GET DIAGNOSTICS n = ROW_COUNT;
    removed := removed || jsonb_build_object('person', n);

    -- Alles andere einzeln: was noch gebraucht wird, bleibt.
    FOR r IN
        SELECT d.kind, d.object_id,
               CASE d.kind WHEN 'role' THEN 1 WHEN 'asset' THEN 2 WHEN 'template' THEN 3 WHEN 'catalog' THEN 4
                           WHEN 'account' THEN 5 WHEN 'group' THEN 6 ELSE 7 END AS step,
               CASE d.kind WHEN 'area' THEN cardinality(bt_area_path(d.object_id)) ELSE 0 END AS depth
        FROM demo_objects d WHERE d.kind IN ('role', 'asset', 'template', 'catalog', 'account', 'group', 'area')
        ORDER BY 3, 4 DESC, d.object_id
    LOOP
        BEGIN
            n := 0;
            IF r.kind = 'role' THEN
                -- Nur, wenn keine echte Person sie hat.
                IF NOT EXISTS (SELECT 1 FROM person_roles WHERE role_id = r.object_id) THEN
                    DELETE FROM roles WHERE id = r.object_id;
                    GET DIAGNOSTICS n = ROW_COUNT;
                END IF;
            ELSIF r.kind = 'asset' THEN
                IF NOT EXISTS (SELECT 1 FROM asset_issues WHERE asset_id = r.object_id) THEN
                    DELETE FROM assets WHERE id = r.object_id;
                    GET DIAGNOSTICS n = ROW_COUNT;
                END IF;
            ELSIF r.kind = 'template' THEN
                DELETE FROM checklist_templates WHERE id = r.object_id;
                GET DIAGNOSTICS n = ROW_COUNT;
            ELSIF r.kind = 'catalog' THEN
                DELETE FROM catalog WHERE id = r.object_id;
                GET DIAGNOSTICS n = ROW_COUNT;
            ELSIF r.kind = 'account' THEN
                IF r.object_id IS DISTINCT FROM keep_account THEN
                    DELETE FROM accounts WHERE id = r.object_id;
                    GET DIAGNOSTICS n = ROW_COUNT;
                END IF;
            ELSIF r.kind = 'group' THEN
                IF NOT EXISTS (SELECT 1 FROM group_members WHERE group_id = r.object_id) THEN
                    DELETE FROM groups WHERE id = r.object_id;
                    GET DIAGNOSTICS n = ROW_COUNT;
                END IF;
            ELSE
                DELETE FROM areas WHERE id = r.object_id;
                GET DIAGNOSTICS n = ROW_COUNT;
            END IF;
            IF n > 0 THEN
                removed := removed || jsonb_build_object(r.kind, COALESCE((removed ->> r.kind)::bigint, 0) + 1);
            ELSE
                kept := kept || jsonb_build_object('kind', r.kind, 'id', r.object_id);
            END IF;
        EXCEPTION WHEN foreign_key_violation THEN
            -- Ein Konto mit Verlauf in der Verwaltung lässt sich nicht löschen, aber sperren.
            IF r.kind = 'account' THEN
                UPDATE accounts SET active = false, is_admin = false WHERE id = r.object_id;
                DELETE FROM sessions WHERE account_id = r.object_id;
            END IF;
            kept := kept || jsonb_build_object('kind', r.kind, 'id', r.object_id);
        END;
    END LOOP;

    -- Was schon gelöscht war, zählt nicht als behalten.
    SELECT COALESCE(jsonb_agg(k), '[]') INTO kept FROM jsonb_array_elements(kept) k
    WHERE CASE k ->> 'kind'
        WHEN 'role' THEN EXISTS (SELECT 1 FROM roles WHERE id = (k ->> 'id')::bigint)
        WHEN 'asset' THEN EXISTS (SELECT 1 FROM assets WHERE id = (k ->> 'id')::bigint)
        WHEN 'template' THEN EXISTS (SELECT 1 FROM checklist_templates WHERE id = (k ->> 'id')::bigint)
        WHEN 'catalog' THEN EXISTS (SELECT 1 FROM catalog WHERE id = (k ->> 'id')::bigint)
        WHEN 'account' THEN EXISTS (SELECT 1 FROM accounts WHERE id = (k ->> 'id')::bigint)
        WHEN 'group' THEN EXISTS (SELECT 1 FROM groups WHERE id = (k ->> 'id')::bigint)
        ELSE EXISTS (SELECT 1 FROM areas WHERE id = (k ->> 'id')::bigint) END;
    DELETE FROM demo_objects;
    PERFORM bt_match_directory();
    PERFORM set_config('bt.maintenance', previous, true);
    RETURN jsonb_build_object('removed', removed, 'kept', kept);
END
$$;
REVOKE ALL ON FUNCTION bt_remove_demo(BIGINT) FROM PUBLIC;

SELECT set_config('bt.maintenance', '', true);
