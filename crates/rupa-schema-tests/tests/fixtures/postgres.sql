CREATE TABLE tagged (
    id     bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    labels text[] NOT NULL,
    scores double precision[]
);
CREATE SCHEMA sales;
CREATE TYPE mood AS ENUM ('happy', 'in_progress', 'very sad');
COMMENT ON TYPE mood IS 'How someone feels.';
CREATE TYPE sales.priority AS ENUM ('low', 'high');
CREATE TYPE address AS (street text, "zip code" varchar(10), mood mood, lines text[]);
CREATE TYPE shipment AS (origin address, stops address[]);
CREATE DOMAIN email AS text CHECK (VALUE LIKE '%@%');
CREATE TABLE profiles (
    id        bigint PRIMARY KEY,
    mood      mood NOT NULL,
    moods     mood[],
    home      address,
    shipments shipment[] NOT NULL,
    email     email NOT NULL,
    priority  sales.priority NOT NULL,
    search    tsvector
);
