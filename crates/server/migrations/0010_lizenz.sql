-- Lizenz: eingespielte Lizenzdateien (Verlauf, die neueste gilt) und der tägliche Höchststand der
-- verwalteten Personen als Grundlage der Abrechnung. Nur Erweiterungen (siehe db.rs).

SELECT set_config('bt.maintenance', 'on', true);

-- Jede eingespielte Lizenzdatei bleibt erhalten: so ist nachvollziehbar, ab wann welche Menge galt.
CREATE TABLE license_files (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    -- Die Datei wie geliefert (Nutzdaten und Signatur); geprüft wird bei jedem Lesen.
    content       TEXT        NOT NULL,
    license_id    TEXT        NOT NULL,
    installed_by  TEXT        NOT NULL,
    installed_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Höchststand je Tag; dazu die an diesem Tag geltende Lizenz, damit spätere Änderungen die
-- Vergangenheit nicht umschreiben.
CREATE TABLE license_usage (
    day         DATE    PRIMARY KEY,
    persons     INTEGER NOT NULL,
    licensed    INTEGER NOT NULL DEFAULT 0,
    license_id  TEXT    NOT NULL DEFAULT ''
);

-- Anzahl der verwalteten Personen, ohne dass die Betriebsrolle die Personen selbst sehen muss
-- (Row-Level Security): alle außer ausgetretenen, anonymisierten und Beispieldaten. Läuft als
-- Eigentümerrolle im Wartungsmodus und gibt nur die Zahl zurück.
CREATE FUNCTION bt_license_persons() RETURNS INTEGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE
    previous TEXT := COALESCE(current_setting('bt.maintenance', true), '');
    counted INTEGER;
BEGIN
    PERFORM set_config('bt.maintenance', 'on', true);
    SELECT count(*) INTO counted
    FROM persons p
    WHERE p.status <> 'left'
      AND p.anonymized_at IS NULL
      AND NOT EXISTS (SELECT 1 FROM demo_objects d WHERE d.kind = 'person' AND d.object_id = p.id);
    PERFORM set_config('bt.maintenance', previous, true);
    RETURN counted;
END
$$;
REVOKE ALL ON FUNCTION bt_license_persons() FROM PUBLIC;

SELECT set_config('bt.maintenance', '', true);
