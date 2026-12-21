DROP TABLE IF EXISTS conformance.orders;
DROP TABLE IF EXISTS conformance.status_notes;
DROP TABLE IF EXISTS conformance.domain_orders;
CREATE TABLE conformance.orders (
    id       INTEGER PRIMARY KEY,
    status   VARCHAR(256) NOT NULL,
    previous VARCHAR(256),
    size     VARCHAR(256) NOT NULL
);
CREATE TABLE conformance.status_notes (
    status VARCHAR(256) NOT NULL PRIMARY KEY,
    note   TEXT NOT NULL,
    size   VARCHAR(256)
);
CREATE TABLE conformance.domain_orders (
    id       INTEGER PRIMARY KEY,
    status   VARCHAR(256) NOT NULL,
    previous VARCHAR(256),
    size     VARCHAR(256) NOT NULL,
    note     TEXT NOT NULL,
    quantity INTEGER NOT NULL
);
