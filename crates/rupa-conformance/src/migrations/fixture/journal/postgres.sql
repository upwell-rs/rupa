CREATE TABLE _rupa_migrations (
    id              bigint      GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    kind            text        NOT NULL,
    version         text,
    checksum        bytea,
    policy          text,
    status          text,
    reason          text,
    evidence        text,
    started_at      timestamptz NOT NULL DEFAULT clock_timestamp(),
    finished_at     timestamptz,
    schema_version  integer,
    stream          text,
    scheme          text,
    checksum_format text,
    owner           text,
    undoes          bigint,
    covered_by      bigint,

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
        AND length(checksum) = 32
    )),
    CHECK ((kind = 'down') = (undoes IS NOT NULL)),
    CHECK ((kind = 'covered') = (covered_by IS NOT NULL))
)
