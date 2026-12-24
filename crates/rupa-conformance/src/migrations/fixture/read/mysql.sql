CREATE TABLE people (
    org INT NOT NULL,
    id BIGINT NOT NULL AUTO_INCREMENT,
    name VARCHAR(40) NOT NULL COMMENT 'What they''re called',
    active BOOLEAN NOT NULL DEFAULT TRUE,
    amount DECIMAL(10, 2) NOT NULL DEFAULT 0,
    doubled DECIMAL(12, 2) AS (amount * 2) STORED,
    halved DOUBLE AS (amount / 2) VIRTUAL,
    feeling ENUM('sad', 'it''s, ok', 'a\\b', 'line\nbreak', '') DEFAULT 'sad',
    tags SET('one', 'two''s'),
    seen DATETIME(6) DEFAULT CURRENT_TIMESTAMP(6),
    changed TIMESTAMP NULL,
    counted INT UNSIGNED,
    bio TEXT,
    spot POINT NOT NULL SRID 0,
    nothing INT DEFAULT (NULL),
    word VARCHAR(9) DEFAULT 'NULL',
    PRIMARY KEY (org, id),
    UNIQUE KEY people_name (name, org),
    UNIQUE KEY people_lower ((lower(name)), org DESC),
    KEY people_id (id),
    KEY people_bio (bio(12)),
    SPATIAL KEY people_spot (spot)
) COMMENT 'Everyone';
CREATE TABLE visits (
    visitor BIGINT,
    visitor_org INT,
    CONSTRAINT visits_person FOREIGN KEY (visitor_org, visitor)
        REFERENCES people (org, id) ON DELETE CASCADE ON UPDATE RESTRICT
);
CREATE VIEW people_names AS SELECT name FROM people;
CREATE FUNCTION doubled(n INT) RETURNS INT DETERMINISTIC RETURN n * 2;
CREATE PROCEDURE doubled(n INT) SELECT n * 2;
CREATE TRIGGER touched BEFORE INSERT ON people FOR EACH ROW SET NEW.counted = 1;
CREATE EVENT nightly ON SCHEDULE EVERY 1 DAY DISABLE DO DELETE FROM visits;
