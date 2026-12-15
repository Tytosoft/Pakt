-- Korrekturen aus dem Review vor 1.1.0: Austrittsakte für Externe, Admin-Rechte nur aus den Netzen der Verwaltung.

-- Austrittsakte: Externe zählen erst als austretend, wenn ihr Vertragsende in 30 Tagen erreicht ist
-- (exit_date ist bei ihnen immer gesetzt).
DROP POLICY persons_offboarding ON persons;
CREATE POLICY persons_offboarding ON persons
    USING (current_setting('bt.offboarding', true) = '1' AND bt_is_fulfiller()
           AND ((left_at IS NULL AND exit_date IS NOT NULL AND (kind <> 'external' OR exit_date <= current_date + 30))
                OR left_at > now() - interval '30 days'))
    WITH CHECK (current_setting('bt.offboarding', true) = '1' AND bt_is_fulfiller()
                AND ((left_at IS NULL AND exit_date IS NOT NULL AND (kind <> 'external' OR exit_date <= current_date + 30))
                     OR left_at > now() - interval '30 days'));

-- Außerhalb der Netze der Verwaltung (`bt.no_admin` = '1') sieht ein Administrator nur seine eigenen Bereiche.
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
        WHEN current_setting('bt.no_admin', true) IS DISTINCT FROM '1'
             AND EXISTS (SELECT 1 FROM accounts a, me WHERE a.id = me.id AND a.is_admin AND a.active)
            THEN (SELECT array_agg(id) FROM areas)
        ELSE (SELECT array_agg(id) FROM tree)
    END
$$;
