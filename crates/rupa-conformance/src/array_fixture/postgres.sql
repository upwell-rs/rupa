CREATE TABLE conformance.bags (
    id       bigint PRIMARY KEY,
    flags    boolean[] NOT NULL,
    smalls   smallint[] NOT NULL,
    counts   integer[] NOT NULL,
    bigs     bigint[] NOT NULL,
    ratios   real[] NOT NULL,
    weights  double precision[] NOT NULL,
    labels   text[] NOT NULL,
    codes    varchar(8)[] NOT NULL,
    blobs    bytea[] NOT NULL,
    chunks   bytea[] NOT NULL,
    keys     bytea[] NOT NULL,
    ids      uuid[] NOT NULL,
    days     date[] NOT NULL,
    times    time[] NOT NULL,
    locals   timestamp[] NOT NULL,
    stamps   timestamptz[] NOT NULL,
    metas    jsonb[] NOT NULL,
    prices   numeric(10, 2)[] NOT NULL,
    statuses "Order Types"."order ""status"""[] NOT NULL,
    sizes    text[] NOT NULL,
    points   "Composite Types".point[] NOT NULL,
    contents "Composite Types"."parcel ""contents"""[] NOT NULL
);
CREATE TABLE conformance.tagged (
    id       bigint PRIMARY KEY,
    tags     text[] NOT NULL,
    scores   integer[],
    statuses "Order Types"."order ""status"""[] NOT NULL,
    points   "Composite Types".point[] NOT NULL
);
DO $types$
BEGIN
    CREATE TYPE "Composite Types".badge AS (
        tags        text[],
        statuses    "Order Types"."order ""status"""[],
        points      "Composite Types".point[],
        permissions bit(64)
    );
EXCEPTION
    WHEN duplicate_object THEN NULL;
END
$types$;
CREATE TABLE conformance.badges (
    id    bigint PRIMARY KEY,
    badge "Composite Types".badge NOT NULL
);
