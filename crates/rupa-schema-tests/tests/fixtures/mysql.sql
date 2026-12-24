CREATE TABLE orders (
    id     bigint PRIMARY KEY,
    status enum('new', 'in progress', 'done') NOT NULL,
    flags  set('express', 'urgent', 'gift')
) COMMENT 'Orders of a shop.';
ALTER TABLE orders MODIFY flags set('fragile', 'express', 'urgent', 'gift');
CREATE TABLE invoices (
    id     bigint PRIMARY KEY,
    status enum('done', 'new', 'in progress') NOT NULL,
    tags   set('express', 'urgent', 'gift') NOT NULL
);
