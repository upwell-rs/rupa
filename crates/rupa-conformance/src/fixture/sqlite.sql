DROP TABLE IF EXISTS conformance.labels;
DROP TABLE IF EXISTS conformance.cart_categories;
DROP TABLE IF EXISTS conformance.cart_orders;
DROP TABLE IF EXISTS conformance.cart_buyers;
DROP TABLE IF EXISTS conformance.cart_addresses;
DROP TABLE IF EXISTS conformance.cart_codes;
DROP TABLE IF EXISTS conformance.cart_options;
DROP TABLE IF EXISTS conformance.cart_slots;
DROP TABLE IF EXISTS conformance.cart_marks;
DROP TABLE IF EXISTS conformance.cart_lines;
DROP TABLE IF EXISTS conformance.carts;
DROP TABLE IF EXISTS conformance.items;
DROP TABLE IF EXISTS conformance.notes;
DROP TABLE IF EXISTS conformance.reviews;
DROP TABLE IF EXISTS conformance.tokens;
DROP TABLE IF EXISTS conformance.documents;
DROP TABLE IF EXISTS conformance.prices;
DROP TABLE IF EXISTS conformance.settings;
DROP TABLE IF EXISTS conformance.stacks;
DROP TABLE IF EXISTS conformance.blobs;
DROP TABLE IF EXISTS conformance.files;
DROP TABLE IF EXISTS conformance.entries;
CREATE TABLE conformance.items (
    id      INTEGER PRIMARY KEY,
    name    TEXT NOT NULL,
    label   TEXT,
    qty     INTEGER NOT NULL,
    active  INTEGER NOT NULL,
    created TEXT NOT NULL,
    meta    TEXT NOT NULL,
    extra   TEXT
);
CREATE TABLE conformance.notes (
    id      INTEGER PRIMARY KEY,
    title   TEXT NOT NULL,
    body    TEXT,
    pinned  INTEGER NOT NULL
);
CREATE TABLE conformance.reviews (
    id      INTEGER PRIMARY KEY,
    item_id INTEGER NOT NULL,
    stars   INTEGER NOT NULL,
    comment TEXT
);
CREATE TABLE conformance.tokens (
    id      INTEGER PRIMARY KEY,
    slug    TEXT NOT NULL CHECK (length(slug) <= 16),
    digest  BLOB NOT NULL CHECK (length(CAST(digest AS BLOB)) = 4),
    secret  BLOB NOT NULL CHECK (length(CAST(secret AS BLOB)) <= 8),
    salt    BLOB CHECK (length(CAST(salt AS BLOB)) <= 8)
);
CREATE TABLE conformance.documents (
    id       INTEGER PRIMARY KEY,
    body     TEXT NOT NULL,
    previous TEXT,
    note     TEXT NOT NULL
);
CREATE TABLE conformance.prices (
    id      INTEGER PRIMARY KEY,
    amount  INTEGER NOT NULL,
    wide    INTEGER NOT NULL,
    ratio   INTEGER

);
CREATE TABLE conformance.settings (
    id      INTEGER PRIMARY KEY,
    stack   TEXT NOT NULL,
    key     TEXT NOT NULL,
    value   TEXT NOT NULL,
    hits    INTEGER NOT NULL,
    CONSTRAINT settings_stack_key UNIQUE (stack, key)
);
CREATE TABLE conformance.stacks (
    name    TEXT PRIMARY KEY,
    title   TEXT NOT NULL
);
CREATE TABLE conformance.blobs (
    digest  BLOB PRIMARY KEY CHECK (length(CAST(digest AS BLOB)) <= 8),
    size    INTEGER NOT NULL
);
CREATE TABLE conformance.files (
    path    BLOB PRIMARY KEY,
    body    BLOB NOT NULL,
    preview BLOB
);
CREATE TABLE conformance.entries (
    stack   TEXT NOT NULL,
    key     TEXT NOT NULL,
    value   TEXT NOT NULL,
    hits    INTEGER NOT NULL,
    PRIMARY KEY (stack, key)
);
CREATE TABLE conformance.labels (
    id      INTEGER PRIMARY KEY,
    item_id INTEGER NOT NULL REFERENCES items (id),
    name    TEXT NOT NULL,
    CONSTRAINT labels_name_not_empty CHECK (name <> '')
);
CREATE TABLE conformance.carts (
    id      INTEGER PRIMARY KEY,
    note    TEXT NOT NULL
);
CREATE TABLE conformance.cart_lines (
    id      INTEGER PRIMARY KEY,
    cart_id INTEGER NOT NULL,
    sku     TEXT NOT NULL,
    qty     INTEGER NOT NULL,
    item_id INTEGER,
    CONSTRAINT cart_lines_sku UNIQUE (cart_id, sku)
);
CREATE TABLE conformance.cart_marks (
    id      INTEGER PRIMARY KEY,
    line_id INTEGER NOT NULL,
    label   TEXT NOT NULL
);
CREATE TABLE conformance.cart_slots (
    cart_id INTEGER NOT NULL,
    slot    INTEGER NOT NULL,
    name    TEXT NOT NULL,
    PRIMARY KEY (cart_id, slot)
);
CREATE TABLE conformance.cart_options (
    cart_id INTEGER NOT NULL,
    kind    TEXT NOT NULL,
    code    TEXT NOT NULL,
    amount  INTEGER NOT NULL,
    PRIMARY KEY (cart_id, kind, code)
);
CREATE TABLE conformance.cart_codes (
    code     TEXT PRIMARY KEY,
    cart_id  INTEGER NOT NULL,
    amount   INTEGER NOT NULL,
    buyer_id INTEGER
);
CREATE TABLE conformance.cart_addresses (
    id      INTEGER PRIMARY KEY,
    city    TEXT NOT NULL
);
CREATE TABLE conformance.cart_buyers (
    id         INTEGER PRIMARY KEY,
    name       TEXT NOT NULL,
    address_id INTEGER REFERENCES cart_addresses (id)
);
CREATE TABLE conformance.cart_orders (
    id        INTEGER PRIMARY KEY,
    note      TEXT NOT NULL,
    buyer_id  INTEGER NOT NULL REFERENCES cart_buyers (id),
    payer_id  INTEGER REFERENCES cart_buyers (id),
    seat_cart INTEGER,
    seat_slot INTEGER,
    FOREIGN KEY (seat_cart, seat_slot) REFERENCES cart_slots (cart_id, slot)
);
CREATE TABLE conformance.cart_categories (
    id        INTEGER PRIMARY KEY,
    name      TEXT NOT NULL,
    parent_id INTEGER REFERENCES cart_categories (id),
    pinned_id INTEGER REFERENCES cart_categories (id)
);
