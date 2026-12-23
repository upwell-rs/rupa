-- Authors and their books, from SQL alone.
CREATE TABLE authors (
    id INTEGER PRIMARY KEY,
    name VARCHAR(80) NOT NULL UNIQUE -- As on the cover.
);
-- One row per <edition>.
CREATE TABLE books (
    id INTEGER PRIMARY KEY,
    author_id INTEGER NOT NULL REFERENCES authors (id),
    title TEXT NOT NULL,
    pages INTEGER
);
CREATE INDEX books_author ON books (author_id);
