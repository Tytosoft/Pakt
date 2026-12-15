-- Complete the anonymization: exit reason, "without notice" flag and planner of an exit (0012) were kept for
-- persons that were already anonymized. Data only, no schema change (see db.rs).

SELECT set_config('bt.maintenance', 'on', true);

UPDATE persons SET exit_reason = '', exit_urgent = false, exit_planned_by = NULL
WHERE anonymized_at IS NOT NULL
  AND (exit_reason <> '' OR exit_urgent OR exit_planned_by IS NOT NULL);

SELECT set_config('bt.maintenance', '', true);
