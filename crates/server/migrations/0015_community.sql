-- Community-Version: Die Grenze von 25 verwalteten Personen gilt auch in der Datenbank, damit sie sich
-- nicht mit einem Einfügen per SQL umgehen lässt. Nur Erweiterungen (siehe db.rs).

SELECT set_config('bt.maintenance', 'on', true);

-- Zählung neu: Beispielpersonen zählen nicht, aber es werden höchstens 16 abgezogen (so viele bringen die
-- Beispieldaten mit). Wer mehr Personen als Beispiel markiert, zählt den Rest mit.
CREATE OR REPLACE FUNCTION bt_license_persons() RETURNS INTEGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
DECLARE
    previous TEXT := COALESCE(current_setting('bt.maintenance', true), '');
    counted INTEGER;
    demo INTEGER;
BEGIN
    PERFORM set_config('bt.maintenance', 'on', true);
    SELECT count(*),
           count(*) FILTER (WHERE EXISTS (SELECT 1 FROM demo_objects d WHERE d.kind = 'person' AND d.object_id = p.id))
      INTO counted, demo
    FROM persons p
    WHERE p.status <> 'left'
      AND p.anonymized_at IS NULL;
    PERFORM set_config('bt.maintenance', previous, true);
    RETURN counted - LEAST(demo, 16);
END
$$;
REVOKE ALL ON FUNCTION bt_license_persons() FROM PUBLIC;

-- Ohne Lizenzdatei (Community-Version) darf keine 26. Person entstehen: weder durch Einfügen noch durch
-- Zurückholen einer ausgetretenen Person. Der Zähler läuft hinter derselben Sperre wie die Prüfung im Server,
-- gleichzeitige Transaktionen zählen also nacheinander. Die Funktion ist VOLATILE und sieht deshalb auch Zeilen,
-- die dieselbe Anweisung vorher eingefügt hat. Bewusst keine Ausnahme für `bt.maintenance`: diese Einstellung
-- kann jede Rolle selbst setzen.
CREATE FUNCTION bt_person_cap() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND NOT (OLD.status = 'left' AND NEW.status <> 'left') THEN
        RETURN NEW;
    END IF;
    PERFORM pg_advisory_xact_lock(hashtext('pakt-community-personen'));
    IF NOT EXISTS (SELECT 1 FROM license_files) AND bt_license_persons() >= 25 THEN
        RAISE EXCEPTION 'community_limit';
    END IF;
    RETURN NEW;
END
$$;
REVOKE ALL ON FUNCTION bt_person_cap() FROM PUBLIC;

CREATE TRIGGER bt_person_cap BEFORE INSERT OR UPDATE OF status ON persons
    FOR EACH ROW EXECUTE FUNCTION bt_person_cap();

SELECT set_config('bt.maintenance', '', true);
