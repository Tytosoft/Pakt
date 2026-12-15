-- Feste Art je Katalogeintrag (Lizenzen, Teams, Postfächer, Ordner, Anwendungen, Fernzugriff, Sonstiges):
-- Führungskräfte und Übersichten gruppieren danach. Der Bereich (section) bleibt frei und ordnet innerhalb einer Art.

-- Vorschlag aus System, Titel und Kosten; dieselbe Regel steht in RightKind::suggest (model).
CREATE FUNCTION bt_suggest_kind(system TEXT, title TEXT, monthly_cost NUMERIC) RETURNS TEXT
LANGUAGE sql IMMUTABLE SET search_path = public, pg_temp AS $$
    SELECT CASE
        WHEN system = 'files' THEN 'folder'
        WHEN system = 'exchange' THEN 'mailbox'
        WHEN lower(title) LIKE '%vpn%' OR lower(title) LIKE '%fernzugriff%' OR lower(title) LIKE '%remote%' THEN 'remote'
        WHEN system = 'entra' AND (monthly_cost IS NOT NULL OR lower(title) LIKE '%lizenz%' OR lower(title) LIKE '%license%') THEN 'license'
        WHEN system = 'entra' THEN 'group'
        ELSE 'app'
    END
$$;

ALTER TABLE catalog ADD COLUMN kind TEXT NOT NULL DEFAULT '';
UPDATE catalog SET kind = bt_suggest_kind(system, title, monthly_cost);

-- Ohne Angabe (Import, Übernahme aus dem Abgleich, Beispieldaten) gilt der Vorschlag.
CREATE FUNCTION bt_catalog_kind() RETURNS TRIGGER
LANGUAGE plpgsql SET search_path = public, pg_temp AS $$
BEGIN
    IF NEW.kind = '' THEN
        NEW.kind := bt_suggest_kind(NEW.system, NEW.title, NEW.monthly_cost);
    END IF;
    RETURN NEW;
END
$$;

CREATE TRIGGER catalog_kind BEFORE INSERT OR UPDATE ON catalog
    FOR EACH ROW EXECUTE FUNCTION bt_catalog_kind();

ALTER TABLE catalog ADD CONSTRAINT catalog_kind_check
    CHECK (kind IN ('license', 'group', 'mailbox', 'folder', 'app', 'remote', 'other'));
