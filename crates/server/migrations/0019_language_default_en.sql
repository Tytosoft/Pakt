-- New accounts start with English; existing accounts keep their language.
-- Only the column default changes, so the previous version still runs with this schema.
ALTER TABLE accounts ALTER COLUMN language SET DEFAULT 'en'; -- contract: only the default changes, no data or type change
