-- Tables with every kind of column, type and key.
CREATE TABLE plain (id INTEGER PRIMARY KEY, name TEXT NOT NULL, note text, made DATETIME DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE counted (id INTEGER PRIMARY KEY AUTOINCREMENT, n INT);
CREATE TABLE counted_down (id INTEGER PRIMARY KEY DESC, n INT);
CREATE TABLE shortened (id INT PRIMARY KEY, n INT);
CREATE TABLE in_quotes (id "integer" CONSTRAINT here PRIMARY KEY);
CREATE TABLE commented (id INTEGER/* the row */PRIMARY KEY);
CREATE TABLE sized (id INTEGER(8) PRIMARY KEY);
CREATE TABLE listed (id integer, name text, PRIMARY KEY (ID DESC));
CREATE TABLE listed_counted (id integer, PRIMARY KEY (id AUTOINCREMENT));
CREATE TABLE paired (a INTEGER, b TEXT, c TEXT, PRIMARY KEY (b, A));
CREATE TABLE keyed (id INTEGER PRIMARY KEY, name TEXT) WITHOUT ROWID;
CREATE TABLE exact (id INTEGER PRIMARY KEY, any_of any, data blob NOT NULL, r Real) STRICT;
CREATE TABLE both (id TEXT PRIMARY KEY, n INT) STRICT, WITHOUT ROWID;

CREATE TABLE types (
    a VARCHAR(255), b varchar ( 12 ), c DECIMAL(10, 2), d double precision, e UNSIGNED BIG INT,
    f boolean, g "TEXT", h 'integer', i [my type], j Int, k real, l nvarchar(+10), m json, n timestamp, o INT COMMENT 'x', p text /* not of it */ NOT NULL, q long /* of it */ text
);

CREATE TABLE "Quoted Name" ("The Key" INTEGER PRIMARY KEY, `tick` TEXT, [brack et] TEXT, 'str' TEXT, "say ""hi""" INT);

CREATE TABLE defaults (
    a INT DEFAULT 1, b INT DEFAULT -1, c TEXT DEFAULT 'x', d TEXT DEFAULT NULL, e TEXT DEFAULT (NULL),
    f TEXT DEFAULT (lower('ABC')), g INT DEFAULT (1 + 2) NOT NULL, h TEXT DEFAULT "word", i INT DEFAULT true,
    j BLOB DEFAULT x'00', k INT DEFAULT 1 DEFAULT NULL, l TEXT DEFAULT (
        null
    ), m REAL DEFAULT +1.5, n TEXT DEFAULT word, o INT DEFAULT 0x1F, p TEXT DEFAULT (( NULL ))
);

CREATE TABLE computed (
    a INT, b INT GENERATED ALWAYS AS (a * 2) STORED, c INT AS (a + b), d TEXT GENERATED ALWAYS AS (upper('x)')) VIRTUAL NOT NULL
);

CREATE TABLE nullness (a INT NOT NULL NULL, b INT NULL, c INT CONSTRAINT here NOT NULL ON CONFLICT IGNORE, d INT CONSTRAINT alone);
CREATE TABLE IF NOT EXISTS plain (other TEXT);
CREATE TABLE IF NOT EXISTS main.fresh (a INT);
CREATE TABLE main.named (a INT, "order" INT, key TEXT, action TEXT);

-- next
DROP TABLE main.plain;
DROP TABLE IF EXISTS COUNTED;
DROP TABLE IF EXISTS nothing_here;
CREATE TABLE plain (other TEXT PRIMARY KEY);
CREATE TABLE Counted (id INTEGER PRIMARY KEY);
