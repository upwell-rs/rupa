CREATE TABLE p (id INT PRIMARY KEY, b INT NOT NULL, UNIQUE KEY pair (id, b), UNIQUE KEY (b));
CREATE TABLE names (
    `primary` INT, a INT, b VARCHAR(20) UNIQUE, c INT NOT NULL, d TEXT, e GEOMETRY NOT NULL,
    KEY (`primary`), KEY (a, b), KEY (A), KEY (a DESC), INDEX a_4 (c), KEY (a),
    CONSTRAINT con UNIQUE KEY own (a, c), CONSTRAINT con UNIQUE (b, c), CONSTRAINT UNIQUE (c),
    KEY ((lower(`b`))), KEY ((`a` + `c`), a), UNIQUE functional_index_3 ((abs(`a`))),
    KEY (d(20)), KEY (b(20)), KEY (b(5)), FULLTEXT (d), FULLTEXT KEY words (d) WITH PARSER ngram, SPATIAL INDEX (e),
    CONSTRAINT ignored PRIMARY KEY other (c, a)
);

-- next
CREATE TABLE f (
    x INT, y INT, z INT, w INT,
    FOREIGN KEY (x) REFERENCES p (id),
    CONSTRAINT by_y FOREIGN KEY (y) REFERENCES p (id),
    FOREIGN KEY on_z (z) REFERENCES p (id) ON UPDATE CASCADE,
    FOREIGN KEY (w, y) REFERENCES p (id, b),
    CONSTRAINT f_ibfk_7 FOREIGN KEY (w) REFERENCES p (b)
);
CREATE TABLE f2 (
    x INT, b INT,
    FOREIGN KEY (x) REFERENCES p (id),
    FOREIGN KEY (x) REFERENCES p (id) ON DELETE CASCADE,
    FOREIGN KEY (x, b) REFERENCES p (id, b),
    KEY (b, x)
);
CREATE TABLE f3 (x INT, b INT, KEY (x DESC), KEY (x, b DESC), KEY (b, x), FOREIGN KEY (x) REFERENCES p (id));
CREATE TABLE f4 (x INT, b INT, FOREIGN KEY (x) REFERENCES p (id), KEY (x DESC), KEY (b), FOREIGN KEY (b) REFERENCES p (id));

-- next
ALTER TABLE f ADD FOREIGN KEY (z, y) REFERENCES p (id, b), DROP FOREIGN KEY f_ibfk_7;
ALTER TABLE f ADD FOREIGN KEY (z) REFERENCES p (b);
ALTER TABLE f2 ADD INDEX (x, b);
CREATE INDEX x ON f4 (x);
ALTER TABLE f DROP FOREIGN KEY f_ibfk_1, DROP INDEX x, ADD FOREIGN KEY (x) REFERENCES p (id) ON DELETE SET NULL;
ALTER TABLE f RENAME INDEX x TO x_own;
ALTER TABLE f ADD KEY (x);

-- next
RENAME TABLE f TO g;
ALTER TABLE p RENAME TO parents;
ALTER TABLE g ADD FOREIGN KEY (y) REFERENCES parents (b);
ALTER TABLE parents RENAME COLUMN b TO beta, CHANGE id ident INT NOT NULL;
ALTER TABLE g RENAME COLUMN y TO why;
ALTER TABLE names DROP COLUMN a, DROP INDEX own, DROP INDEX functional_index, DROP INDEX functional_index_2, DROP INDEX functional_index_3;

-- next
CREATE TABLE checked (
    a INT CHECK (a > 0), b INT CONSTRAINT positive CHECK (b > 0) NOT ENFORCED, c INT,
    CHECK (a + b < c), CONSTRAINT CHECK (c > 1), CONSTRAINT checked_chk_9 CHECK (c < 100) ENFORCED
);
ALTER TABLE checked ADD CHECK (b < 7), ADD CONSTRAINT other CHECK (b < 8);
ALTER TABLE checked RENAME TO tested;
ALTER TABLE tested DROP CHECK tested_chk_1, DROP CONSTRAINT other, DROP CHECK tested_chk_2;
ALTER TABLE tested ADD CHECK (a <> 4);
ALTER TABLE tested ALTER CHECK positive ENFORCED;
ALTER TABLE tested DROP COLUMN b;
CREATE TABLE tested_too LIKE tested;
ALTER TABLE tested_too DROP CHECK tested_too_chk_1;
ALTER TABLE g DROP CONSTRAINT by_y, DROP CONSTRAINT g_ibfk_2;

-- next
CREATE TABLE prefixes (a VARCHAR(20), b TEXT, c VARBINARY(9), KEY (a(10)), KEY (b(30), a), KEY (c(9)), UNIQUE KEY (c(4)));
ALTER TABLE prefixes MODIFY a VARCHAR(10);
ALTER TABLE prefixes MODIFY a VARCHAR(30);
ALTER TABLE prefixes MODIFY c INT;
ALTER TABLE prefixes CHANGE b bee TINYTEXT;
ALTER TABLE prefixes DROP COLUMN bee;

-- next
CREATE TABLE owners (id INT PRIMARY KEY, x INT, UNIQUE (id, x));
CREATE TABLE owned (a INT, b INT, c INT, d INT, type INT, words TEXT, KEY own_a (a), KEY own_b (b, c), KEY own_d (d));
ALTER TABLE owned ADD CONSTRAINT own_a FOREIGN KEY (a) REFERENCES owners (id);
ALTER TABLE owned ADD CONSTRAINT own_b FOREIGN KEY own_a (b) REFERENCES owners (id);
ALTER TABLE owned ADD CONSTRAINT own_d FOREIGN KEY (c) REFERENCES owners (id), ADD FOREIGN KEY (c, a) REFERENCES owners (id, x);
ALTER TABLE owned ADD FOREIGN KEY own_a (d, b) REFERENCES owners (id, x), ADD CONSTRAINT own_x FOREIGN KEY (d) REFERENCES owners (id), ADD KEY (d, b, a);
ALTER TABLE owned ADD KEY type (type), ADD UNIQUE KEY type2 TYPE BTREE (type, a), ADD KEY USING BTREE (type), ADD FULLTEXT KEY words (words(20));
CREATE INDEX type3 TYPE BTREE ON owned (type, b);
CREATE TABLE typed_ (id INT, type INT, PRIMARY KEY type (id));
CREATE INDEX type ON typed_ (type);

-- next
CREATE TABLE counted (a INT, CONSTRAINT counted_chk_4294967295 CHECK (a > 5--1), CONSTRAINT counted_ibfk_4294967295 FOREIGN KEY (a) REFERENCES owners (id));
ALTER TABLE counted ADD CHECK (a > 1), ADD CHECK (a > 2), ADD FOREIGN KEY (a) REFERENCES owners (id), ADD FOREIGN KEY (a) REFERENCES owners (id);
ALTER TABLE counted DROP CHECK counted_chk_0, DROP CHECK counted_chk_1, DROP FOREIGN KEY counted_ibfk_1;
CREATE TABLE counted2 (a INT, b INT AS (a--1), CONSTRAINT counted2_ibfk_99999999999 FOREIGN KEY (a) REFERENCES owners (id));
ALTER TABLE counted2 ADD FOREIGN KEY (a) REFERENCES owners (id);
