CREATE SCHEMA IF NOT EXISTS "Order Types";
DO $types$
BEGIN
    CREATE TYPE "Order Types"."order ""status""" AS ENUM ('new', 'in-progress', 'On Hold', 'it''s "done"');
    CREATE DOMAIN "Order Types".any_status AS "Order Types"."order ""status""";
    CREATE DOMAIN "Order Types".known_status AS "Order Types".any_status CHECK (VALUE IS NOT NULL);
    CREATE DOMAIN "Order Types".short_text AS text CHECK (length(VALUE) < 20);
    CREATE DOMAIN "Order Types".quantity AS integer CHECK (VALUE > 0);
EXCEPTION
    WHEN duplicate_object THEN NULL;
END
$types$;
CREATE TABLE conformance.orders (
    id       bigint PRIMARY KEY,
    status   "Order Types"."order ""status""" NOT NULL,
    previous "Order Types"."order ""status""",
    size     text NOT NULL
);
CREATE TABLE conformance.status_notes (
    status "Order Types"."order ""status""" PRIMARY KEY,
    note   text NOT NULL,
    size   text
);
CREATE TABLE conformance.domain_orders (
    id       bigint PRIMARY KEY,
    status   "Order Types".known_status NOT NULL,
    previous "Order Types".any_status,
    size     "Order Types".short_text NOT NULL,
    note     "Order Types".short_text NOT NULL,
    quantity "Order Types".quantity NOT NULL
);
