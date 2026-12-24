-- Whether a book is out.
ALTER TABLE books ADD COLUMN published BOOLEAN NOT NULL DEFAULT 0;
