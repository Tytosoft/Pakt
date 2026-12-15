-- Neuer Name: Riegel heißt jetzt Pakt. Die Texte des Abgleichs kommen aus der Datenbank: Funktion mit neuem
-- Namen (sonst unverändert aus 0004) und vorhandene Abweichungen nachziehen. Protokoll und Verlauf bleiben,
-- wie sie geschrieben wurden (Hash-Kette).

SELECT set_config('bt.maintenance', 'on', true);

UPDATE drifts SET finding = replace(finding, 'Riegel', 'Pakt') WHERE finding LIKE '%Riegel%';

CREATE OR REPLACE FUNCTION bt_refresh_drifts() RETURNS INTEGER
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public AS $$
DECLARE
    previous TEXT := COALESCE(current_setting('bt.maintenance', true), '');
    root     BIGINT;
    total    INTEGER;
BEGIN
    PERFORM set_config('bt.maintenance', 'on', true);
    SELECT id INTO root FROM areas WHERE parent_id IS NULL ORDER BY id LIMIT 1;
    DELETE FROM drifts WHERE origin = 'connector' AND resolved_at IS NULL;

    -- Gruppen in AD und Entra ID: Mitglied, aber kein Recht in Pakt.
    INSERT INTO drifts (area_id, person_id, object, who, since, finding, tone, origin, key, kind, catalog_id, login, system)
    SELECT DISTINCT ON (k.key) COALESCE(p.area_id, root), p.id, c.target, COALESCE(p.name, NULLIF(da.display_name, ''), m.login),
           COALESCE(to_char(m.last_used, 'DD.MM.YYYY'), '–'),
           CASE WHEN p.id IS NULL THEN 'Konto ohne Person in Pakt ist Mitglied' ELSE 'im Zielsystem, aber nicht in Pakt' END,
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

    -- Gruppen: in Pakt wirksam, im Zielsystem fehlt die Mitgliedschaft (nur gemeldete Systeme).
    INSERT INTO drifts (area_id, person_id, object, who, since, finding, tone, origin, key, kind, catalog_id, login, system)
    SELECT DISTINCT ON (k.key) p.area_id, p.id, c.target, p.name, to_char(e.since, 'DD.MM.YYYY'),
           'in Pakt wirksam, fehlt im Zielsystem', 'warn', 'connector', k.key, 'missing', c.id, da.login, da.system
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

    -- Postfächer: Berechtigung ohne Recht in Pakt.
    INSERT INTO drifts (area_id, person_id, object, who, since, finding, tone, origin, key, kind, catalog_id, login, system)
    SELECT DISTINCT ON (k.key) COALESCE(p.area_id, root), p.id, mp.mailbox || ' · ' || mp."right", COALESCE(p.name, mp.login), '–',
           CASE WHEN p.id IS NULL THEN 'Postfachrecht für ein Konto ohne Person' ELSE 'Postfachrecht ohne Recht in Pakt' END,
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

    -- Postfächer: in Pakt wirksam, in Exchange fehlt die Berechtigung.
    INSERT INTO drifts (area_id, person_id, object, who, since, finding, tone, origin, key, kind, catalog_id, login, system)
    SELECT DISTINCT ON (k.key) p.area_id, p.id, c.target, p.name, to_char(e.since, 'DD.MM.YYYY'),
           'in Pakt wirksam, fehlt in Exchange', 'warn', 'connector', k.key, 'missing', c.id, p.email, 'exchange'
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

SELECT set_config('bt.maintenance', '', true);
