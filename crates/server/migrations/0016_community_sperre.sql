-- Die Personengrenze der Community-Version (0015) nimmt die Sperre nur noch, wenn überhaupt gezählt werden muss:
-- Mit Lizenzdatei laufen Einfügungen ohne gemeinsame Sperre nebeneinander her. Ohne Lizenzdatei wird nach der
-- Sperre noch einmal geprüft, damit eine zwischendurch eingespielte Lizenz nichts verfälscht. Nur Erweiterungen (siehe db.rs).
CREATE OR REPLACE FUNCTION bt_person_cap() RETURNS trigger
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public, pg_temp AS $$
BEGIN
    IF TG_OP = 'UPDATE' AND NOT (OLD.status = 'left' AND NEW.status <> 'left') THEN
        RETURN NEW;
    END IF;
    IF EXISTS (SELECT 1 FROM license_files) THEN
        RETURN NEW;
    END IF;
    PERFORM pg_advisory_xact_lock(hashtext('pakt-community-personen'));
    IF NOT EXISTS (SELECT 1 FROM license_files) AND bt_license_persons() >= 25 THEN
        RAISE EXCEPTION 'community_limit';
    END IF;
    RETURN NEW;
END
$$;
