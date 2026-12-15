-- Lagebild: Verlauf der Läufe je Zielsystem für die Zustands-Zeitleiste im Dashboard.
-- Ein Eintrag je Lieferung des Agenten und System (ok oder mit Warnungen) und je Durchgang des
-- Ticketsystems (ok oder Fehler). Enthält keine Personendaten; gehalten werden 30 Tage.

CREATE TABLE connector_runs (
    id            BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    system        TEXT        NOT NULL CHECK (system IN ('ad', 'entra', 'files', 'exchange', 'ticket')),
    connector_id  BIGINT      REFERENCES connectors (id) ON DELETE CASCADE,
    source        TEXT        NOT NULL DEFAULT '',
    at            TIMESTAMPTZ NOT NULL DEFAULT now(),
    state         TEXT        NOT NULL CHECK (state IN ('ok', 'warn', 'error')),
    detail        TEXT        NOT NULL DEFAULT ''
);
CREATE INDEX connector_runs_at ON connector_runs (system, at);

-- Tageswerte für Anträge (gestellt und entschieden) brauchen die Zeitpunkte schnell.
CREATE INDEX requests_created ON requests (created_at);
CREATE INDEX requests_decided ON requests (decided_at) WHERE decided_at IS NOT NULL;
