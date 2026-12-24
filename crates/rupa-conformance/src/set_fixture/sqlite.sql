DROP TABLE IF EXISTS conformance.grants;
CREATE TABLE conformance.grants (
    id          INTEGER PRIMARY KEY,
    permissions INTEGER NOT NULL,
    previous    INTEGER,
    bits        INTEGER
);
