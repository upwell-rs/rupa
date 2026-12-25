DROP DATABASE IF EXISTS conformance;
CREATE DATABASE conformance CHARACTER SET utf8mb4 COLLATE utf8mb4_bin;
CREATE TABLE conformance.items (
    id      BIGINT PRIMARY KEY,
    name    VARCHAR(255) NOT NULL,
    label   VARCHAR(255),
    qty     INT NOT NULL,
    active  BOOLEAN NOT NULL,
    created DATETIME(6) NOT NULL,
    meta    JSON NOT NULL,
    extra   JSON
);
CREATE TABLE conformance.notes (
    id      BIGINT AUTO_INCREMENT PRIMARY KEY,
    title   VARCHAR(255) NOT NULL,
    body    TEXT,
    pinned  BOOLEAN NOT NULL
);
CREATE TABLE conformance.reviews (
    id      BIGINT PRIMARY KEY,
    item_id BIGINT NOT NULL,
    stars   INT NOT NULL,
    comment TEXT
);
CREATE TABLE conformance.tokens (
    id      BIGINT PRIMARY KEY,
    slug    VARCHAR(16) NOT NULL,
    digest  VARBINARY(4) NOT NULL CONSTRAINT tokens_digest_length CHECK (length(digest) = 4),
    secret  VARBINARY(8) NOT NULL,
    salt    VARBINARY(8)
);
CREATE TABLE conformance.documents (
    id       BIGINT PRIMARY KEY,
    body     JSON NOT NULL,
    previous JSON,
    note     JSON NOT NULL
);
CREATE TABLE conformance.prices (
    id      BIGINT PRIMARY KEY,
    amount  DECIMAL(6, 2) NOT NULL,
    wide    DECIMAL(18, 4) NOT NULL,
    ratio   DECIMAL(5, 5)

);
CREATE TABLE conformance.settings (
    id      BIGINT AUTO_INCREMENT PRIMARY KEY,
    stack   VARCHAR(64) NOT NULL,
    `key`   VARCHAR(64) NOT NULL,
    `value` VARCHAR(255) NOT NULL,
    hits    BIGINT NOT NULL,
    CONSTRAINT settings_stack_key UNIQUE (stack, `key`)
);
CREATE TABLE conformance.stacks (
    name    VARCHAR(64) PRIMARY KEY,
    title   VARCHAR(255) NOT NULL
);
CREATE TABLE conformance.blobs (
    digest  VARBINARY(8) PRIMARY KEY,
    size    INT NOT NULL
);
CREATE TABLE conformance.files (
    path    VARBINARY(64) PRIMARY KEY,
    body    LONGBLOB NOT NULL,
    preview LONGBLOB
);
CREATE TABLE conformance.entries (
    stack   VARCHAR(64) NOT NULL,
    `key`   VARCHAR(64) NOT NULL,
    `value` VARCHAR(255) NOT NULL,
    hits    BIGINT NOT NULL,
    PRIMARY KEY (stack, `key`)
);
CREATE TABLE conformance.labels (
    id      BIGINT PRIMARY KEY,
    item_id BIGINT NOT NULL,
    name    VARCHAR(255) NOT NULL,
    CONSTRAINT labels_item FOREIGN KEY (item_id) REFERENCES conformance.items (id),
    CONSTRAINT labels_name_not_empty CHECK (name <> '')
);
CREATE TABLE conformance.carts (
    id      BIGINT AUTO_INCREMENT PRIMARY KEY,
    note    VARCHAR(255) NOT NULL
);
CREATE TABLE conformance.cart_lines (
    id      BIGINT AUTO_INCREMENT PRIMARY KEY,
    cart_id BIGINT NOT NULL,
    sku     VARCHAR(64) NOT NULL,
    qty     INT NOT NULL,
    item_id BIGINT,
    CONSTRAINT cart_lines_sku UNIQUE (cart_id, sku)
);
CREATE TABLE conformance.cart_marks (
    id      BIGINT AUTO_INCREMENT PRIMARY KEY,
    line_id BIGINT NOT NULL,
    label   VARCHAR(255) NOT NULL
);
CREATE TABLE conformance.cart_slots (
    cart_id BIGINT NOT NULL,
    slot    INT NOT NULL,
    name    VARCHAR(255) NOT NULL,
    PRIMARY KEY (cart_id, slot)
);
CREATE TABLE conformance.cart_options (
    cart_id BIGINT NOT NULL,
    kind    VARCHAR(64) NOT NULL,
    code    VARCHAR(64) NOT NULL,
    amount  INT NOT NULL,
    PRIMARY KEY (cart_id, kind, code)
);
CREATE TABLE conformance.cart_codes (
    code     VARCHAR(64) PRIMARY KEY,
    cart_id  BIGINT NOT NULL,
    amount   INT NOT NULL,
    buyer_id BIGINT
);
CREATE TABLE conformance.cart_addresses (
    id      BIGINT AUTO_INCREMENT PRIMARY KEY,
    city    VARCHAR(255) NOT NULL
);
CREATE TABLE conformance.cart_buyers (
    id         BIGINT AUTO_INCREMENT PRIMARY KEY,
    name       VARCHAR(255) NOT NULL,
    address_id BIGINT,
    CONSTRAINT cart_buyers_address FOREIGN KEY (address_id)
        REFERENCES conformance.cart_addresses (id)
);
CREATE TABLE conformance.cart_orders (
    id        BIGINT AUTO_INCREMENT PRIMARY KEY,
    note      VARCHAR(255) NOT NULL,
    buyer_id  BIGINT NOT NULL,
    payer_id  BIGINT,
    seat_cart BIGINT,
    seat_slot INT,
    CONSTRAINT cart_orders_buyer FOREIGN KEY (buyer_id)
        REFERENCES conformance.cart_buyers (id),
    CONSTRAINT cart_orders_payer FOREIGN KEY (payer_id)
        REFERENCES conformance.cart_buyers (id),
    CONSTRAINT cart_orders_seat FOREIGN KEY (seat_cart, seat_slot)
        REFERENCES conformance.cart_slots (cart_id, slot)
);
CREATE TABLE conformance.cart_categories (
    id        BIGINT AUTO_INCREMENT PRIMARY KEY,
    name      VARCHAR(255) NOT NULL,
    parent_id BIGINT,
    pinned_id BIGINT,
    CONSTRAINT cart_categories_parent FOREIGN KEY (parent_id)
        REFERENCES conformance.cart_categories (id),
    CONSTRAINT cart_categories_pinned FOREIGN KEY (pinned_id)
        REFERENCES conformance.cart_categories (id)
);
