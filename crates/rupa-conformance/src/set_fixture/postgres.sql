CREATE TABLE conformance.grants (
    id          bigint PRIMARY KEY,
    permissions bit(64) NOT NULL,
    previous    bit(64),
    bits        bit(64)
);
