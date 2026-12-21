CREATE TABLE conformance.orders (
    id       BIGINT PRIMARY KEY,
    status   ENUM('new', 'in-progress', 'On Hold', 'it''s "done"') NOT NULL,
    previous ENUM('new', 'in-progress', 'On Hold', 'it''s "done"'),
    size     ENUM('Small', 'ExtraLarge') NOT NULL
);
CREATE TABLE conformance.status_notes (
    status ENUM('new', 'in-progress', 'On Hold', 'it''s "done"') PRIMARY KEY,
    note   VARCHAR(255) NOT NULL,
    size   ENUM('Small', 'ExtraLarge')
);
CREATE TABLE conformance.domain_orders (
    id       BIGINT PRIMARY KEY,
    status   ENUM('new', 'in-progress', 'On Hold', 'it''s "done"') NOT NULL,
    previous ENUM('new', 'in-progress', 'On Hold', 'it''s "done"'),
    size     ENUM('Small', 'ExtraLarge') NOT NULL,
    note     VARCHAR(255) NOT NULL,
    quantity INT NOT NULL
);
