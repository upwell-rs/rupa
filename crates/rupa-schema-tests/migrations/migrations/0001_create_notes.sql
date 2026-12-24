-- Notes, with a column a later migration drops.
CREATE TABLE notes (
    id INTEGER PRIMARY KEY,
    title TEXT NOT NULL,
    body TEXT,
    pinned BOOLEAN NOT NULL DEFAULT 0,
    legacy TEXT
);
CREATE TABLE blobs (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    data BLOB NOT NULL,
    checksum BLOB
);
INSERT INTO notes (id, title, legacy) VALUES (1, '  seed  ', 'old');
