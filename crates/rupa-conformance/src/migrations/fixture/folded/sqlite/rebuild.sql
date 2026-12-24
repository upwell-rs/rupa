-- A table is made again to change what ALTER TABLE can't.
CREATE TABLE artists (id INTEGER PRIMARY KEY, name TEXT);
CREATE TABLE tracks (id INTEGER PRIMARY KEY, title TEXT, artist INT REFERENCES artists (id), length INT);
CREATE TABLE plays (track INT REFERENCES tracks, at TEXT);
CREATE INDEX tracks_title ON tracks (title);
CREATE TRIGGER tracks_added AFTER INSERT ON tracks BEGIN
    UPDATE artists SET name = CASE WHEN name IS NULL THEN 'new; one' ELSE name END WHERE id = new.artist;
    DELETE FROM plays WHERE track = new.id;
END;

-- next
CREATE TABLE new_tracks (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    title VARCHAR(200) NOT NULL DEFAULT '',
    artist INT NOT NULL REFERENCES artists (id) ON DELETE CASCADE,
    seconds INT CHECK (seconds >= 0),
    follows INT REFERENCES new_tracks (id)
);
INSERT INTO new_tracks (id, title, artist, seconds) SELECT id, coalesce(title, ''), artist, length FROM tracks;
DROP TABLE tracks;
ALTER TABLE new_tracks RENAME TO tracks;
CREATE UNIQUE INDEX tracks_title ON tracks (title, artist);

-- next
DROP TABLE plays;
ALTER TABLE artists RENAME TO _artists_old;
CREATE TABLE artists (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
INSERT INTO artists SELECT * FROM _artists_old;
DROP TABLE _artists_old;
