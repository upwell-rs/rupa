CREATE TABLE conformance.consignments (
    id       BIGINT AUTO_INCREMENT PRIMARY KEY,
    label    VARCHAR(255) NOT NULL,
    revision INT NOT NULL DEFAULT 7
);
CREATE TABLE conformance.consignment_items (
    consignment_id BIGINT NOT NULL REFERENCES conformance.consignments (id),
    number         BIGINT NOT NULL,
    name           VARCHAR(255) NOT NULL,
    PRIMARY KEY (consignment_id, number)
);
