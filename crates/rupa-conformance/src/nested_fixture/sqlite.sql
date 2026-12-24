DROP TABLE IF EXISTS conformance.consignment_items;
DROP TABLE IF EXISTS conformance.consignments;
CREATE TABLE conformance.consignments (
    id       INTEGER PRIMARY KEY,
    label    TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 7
);
CREATE TABLE conformance.consignment_items (
    consignment_id INTEGER NOT NULL REFERENCES consignments (id),
    number         INTEGER NOT NULL,
    name           TEXT NOT NULL,
    PRIMARY KEY (consignment_id, number)
);
