-- What ALTER TABLE can do, and what it does to the rest.
CREATE TABLE parents (id INTEGER PRIMARY KEY, code TEXT UNIQUE, spare INT, gone INT CHECK (gone > 0));
CREATE TABLE children (
    id INTEGER PRIMARY KEY,
    parent INT REFERENCES parents,
    code TEXT REFERENCES Parents (code),
    price INT,
    amount INT,
    total INT AS (price * "amount") STORED,
    CHECK (price > 0 AND amount > 0)
);
CREATE INDEX children_price ON children (price, price + amount) WHERE price > 1 AND "amount" > 2;
CREATE INDEX children_code ON children (code || id, id) WHERE children."price" > 1;
CREATE VIEW cheap AS SELECT id, price FROM children WHERE price < 10;

-- next
ALTER TABLE parents ADD COLUMN note TEXT DEFAULT 'none';
ALTER TABLE parents ADD other INT REFERENCES children (id) ON DELETE CASCADE;
ALTER TABLE parents ADD COLUMN doubled INT AS (spare * 2) CHECK (doubled >= 0);
ALTER TABLE parents ADD COLUMN n INTEGER NOT NULL DEFAULT 0;
ALTER TABLE parents DROP COLUMN gone;
ALTER TABLE parents DROP note;

-- next
ALTER TABLE children RENAME COLUMN price TO cost;
ALTER TABLE children RENAME amount TO "how many";
ALTER TABLE parents RENAME COLUMN CODE TO tag;
ALTER TABLE parents RENAME COLUMN spare TO Spare;

-- next
ALTER TABLE Parents RENAME TO people;
ALTER TABLE main.children RENAME TO "Kids";
ALTER TABLE people DROP COLUMN other;
ALTER TABLE people DROP COLUMN doubled;
ALTER TABLE people DROP COLUMN spare;
DROP INDEX children_price;
DROP VIEW cheap;
CREATE INDEX kids_cost ON kids (COST, [how many]);
