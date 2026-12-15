-- Mein Team: Führungskräfte sehen ihre Mitarbeitenden (persons.manager_id), melden Ein- und Austritte.

-- Fragen an die Führungskraft beim Eintritt (z. B. „Laptop nötig?“): entstehen nur, wenn sie angekreuzt werden.
ALTER TABLE checklist_templates ADD COLUMN ask_manager BOOLEAN NOT NULL DEFAULT false;

-- Grund und „fristlos“ eines gemeldeten Austritts, damit die Austrittsakte sie zeigt.
-- Wer den Austritt geplant hat: Führungskräfte ändern nur selbst gemeldete Austritte.
ALTER TABLE persons
    ADD COLUMN exit_reason     TEXT    NOT NULL DEFAULT '',
    ADD COLUMN exit_urgent     BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN exit_planned_by BIGINT  REFERENCES accounts (id) ON DELETE SET NULL;

-- Person des angemeldeten Kontos.
CREATE FUNCTION bt_my_person() RETURNS BIGINT
LANGUAGE sql STABLE AS $$
    SELECT a.person_id FROM accounts a
    WHERE a.id = NULLIF(current_setting('bt.account_id', true), '')::BIGINT AND a.active
$$;

-- Nur in den Routen von „Mein Team“ (bt.team = '1'): die eigenen Mitarbeitenden. Rechte, Rollen, Anträge
-- und Freigaben folgen über ihre Policies (person_id IN (SELECT id FROM persons)).
CREATE POLICY persons_team ON persons
    USING (current_setting('bt.team', true) = '1' AND manager_id = bt_my_person())
    WITH CHECK (current_setting('bt.team', true) = '1' AND manager_id = bt_my_person());

-- Bereich der eigenen Person. Die eigene Zeile ist für eine reine Führungskraft sonst nicht sichtbar;
-- die Funktion gibt nur diese eine Zahl heraus.
CREATE FUNCTION bt_my_area() RETURNS BIGINT
LANGUAGE plpgsql SECURITY DEFINER SET search_path = public AS $$
DECLARE
    previous TEXT := COALESCE(current_setting('bt.maintenance', true), '');
    result BIGINT;
BEGIN
    PERFORM set_config('bt.maintenance', 'on', true);
    SELECT p.area_id INTO result FROM persons p WHERE p.id = bt_my_person();
    PERFORM set_config('bt.maintenance', previous, true);
    RETURN result;
END
$$;

-- Umsetzer (Mitglied einer Gruppe, die Aufgaben umsetzt) – wie access::is_fulfiller.
CREATE FUNCTION bt_is_fulfiller() RETURNS BOOLEAN
LANGUAGE sql STABLE AS $$
    SELECT EXISTS (SELECT 1 FROM group_members m
                   WHERE m.account_id = NULLIF(current_setting('bt.account_id', true), '')::BIGINT
                     AND m.group_id IN (SELECT group_id FROM fulfil_routes WHERE group_id IS NOT NULL
                                        UNION SELECT fulfil_group_id FROM catalog WHERE fulfil_group_id IS NOT NULL))
$$;

-- Nur in den Routen der Austrittsakte (bt.offboarding = '1'): Umsetzer sehen Personen mit geplantem Austritt
-- oder Austritt in den letzten 30 Tagen, sonst nichts (exit_date bleibt nach dem Austritt stehen, daher left_at IS NULL).
CREATE POLICY persons_offboarding ON persons
    USING (current_setting('bt.offboarding', true) = '1' AND bt_is_fulfiller()
           AND ((left_at IS NULL AND exit_date IS NOT NULL) OR left_at > now() - interval '30 days'))
    WITH CHECK (current_setting('bt.offboarding', true) = '1' AND bt_is_fulfiller()
                AND ((left_at IS NULL AND exit_date IS NOT NULL) OR left_at > now() - interval '30 days'));
