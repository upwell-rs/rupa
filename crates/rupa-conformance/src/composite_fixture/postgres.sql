CREATE SCHEMA IF NOT EXISTS "Composite Types";
DO $types$
BEGIN
    CREATE TYPE "Composite Types".point AS (x integer, y integer);
    CREATE TYPE "Composite Types"."parcel ""contents""" AS (
        fragile boolean,
        small   smallint,
        count   integer,
        big     bigint,
        ratio   real,
        weight  double precision,
        label   text,
        code    varchar(8),
        data    bytea,
        day     date,
        at      time,
        local   timestamp,
        stamp   timestamptz,
        meta    jsonb,
        price   numeric(10, 2),
        status  "Order Types"."order ""status""",
        qty     "Order Types".quantity,
        spot    "Composite Types".point
    );
EXCEPTION
    WHEN duplicate_object THEN NULL;
END
$types$;
CREATE TABLE conformance.parcels (
    id       bigint PRIMARY KEY,
    origin   "Composite Types".point NOT NULL,
    contents "Composite Types"."parcel ""contents"""
);
CREATE TABLE conformance.spots (
    spot "Composite Types".point PRIMARY KEY,
    note text NOT NULL
);
