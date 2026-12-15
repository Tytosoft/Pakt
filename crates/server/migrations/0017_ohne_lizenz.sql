-- Pakt ist Open Source: keine Lizenzdateien und keine Personengrenze mehr.
-- Entfernt die Personengrenze der Community-Version (0015, 0016). Die Tabellen license_files und license_usage
-- (0010) bleiben leer bestehen, weil Migrationen nur erweitern dürfen (Rückweg auf eine ältere Version, siehe db.rs).
DROP TRIGGER IF EXISTS bt_person_cap ON persons;
DROP FUNCTION IF EXISTS bt_person_cap();
DROP FUNCTION IF EXISTS bt_license_persons();
