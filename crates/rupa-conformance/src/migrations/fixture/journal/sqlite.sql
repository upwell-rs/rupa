CREATE TABLE _rupa_migrations (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    kind            TEXT    NOT NULL,
    version         TEXT,
    checksum        BLOB,
    policy          TEXT,
    status          TEXT,
    reason          TEXT,
    evidence        TEXT,
    started_at      TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    finished_at     TEXT,
    schema_version  INTEGER,
    stream          TEXT,
    scheme          TEXT,
    checksum_format TEXT,
    owner           TEXT,
    undoes          INTEGER,
    covered_by      INTEGER,

    CHECK (kind IN ('init', 'up', 'down', 'snapshot', 'adopt', 'covered', 'claim_released')),
    CHECK (kind <> 'init' OR (
        schema_version IS NOT NULL
        AND schema_version = 1
        AND stream IS NOT NULL
        AND scheme IS NOT NULL
        AND checksum_format IS NOT NULL
    )),
    CHECK (kind NOT IN ('up', 'down', 'snapshot') OR (
        version IS NOT NULL
        AND checksum IS NOT NULL
        AND typeof(checksum) = 'blob'
        AND length(checksum) = 32
        AND policy IS NOT NULL
        AND policy IN ('transactional', 'nontransactional')
        AND status IS NOT NULL
        AND status IN ('running', 'applied', 'failed', 'rolled_back', 'recovered', 'abandoned')
    )),
    CHECK (kind <> 'adopt' OR (version IS NOT NULL AND reason IS NOT NULL)),
    CHECK (kind <> 'covered' OR (
        version IS NOT NULL
        AND checksum IS NOT NULL
        AND typeof(checksum) = 'blob'
        AND length(checksum) = 32
    )),
    CHECK ((kind = 'down') = (undoes IS NOT NULL)),
    CHECK ((kind = 'covered') = (covered_by IS NOT NULL))
)
