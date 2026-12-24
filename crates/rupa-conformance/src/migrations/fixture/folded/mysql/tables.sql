# What people write to start with.
CREATE TABLE users (
    id BIGINT NOT NULL AUTO_INCREMENT,
    email VARCHAR(255) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL,
    `display name` VARCHAR(80) DEFAULT NULL COMMENT 'What others see, "as is"',
    is_admin BOOLEAN NOT NULL DEFAULT FALSE,
    status ENUM('active', 'on hold', 'it''s over') NOT NULL DEFAULT 'active',
    roles SET('reader','writer') DEFAULT 'reader',
    settings JSON,
    created_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at TIMESTAMP(3) NULL DEFAULT CURRENT_TIMESTAMP(3) ON UPDATE CURRENT_TIMESTAMP(3),
    PRIMARY KEY (id),
    UNIQUE KEY users_email (email),
    KEY (created_at),
    KEY recent (created_at, updated_at DESC) USING BTREE COMMENT 'for the list'
) ENGINE=InnoDB AUTO_INCREMENT=100 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci COMMENT='People, with "quotes" and it''s fine';

CREATE TABLE IF NOT EXISTS posts (
    id INT PRIMARY KEY AUTO_INCREMENT,
    author_id BIGINT NOT NULL, -- who wrote it
    slug VARCHAR(64) UNIQUE,
    title TEXT NOT NULL,
    body LONGTEXT,
    words INT GENERATED ALWAYS AS (CHAR_LENGTH(body)) STORED,
    title_start VARCHAR(20) AS (LEFT(title, 20)),
    rating DECIMAL(3, 1) CHECK (rating >= 0),
    CHECK (words < 100000),
    CONSTRAINT slugged CHECK (slug <> ''),
    FOREIGN KEY (author_id) REFERENCES users (id) ON DELETE CASCADE ON UPDATE RESTRICT
);

create table if not exists users (nothing int);

-- next
CREATE TABLE `types` (
    `a` integer, `b` int(11), c int1, d tinyint(1), d2 tinyint(4), e smallint(5), f middleint, g int8,
    h bool default true, i dec, j numeric(8), k fixed(8, 3), l float(10), m float(30), n double precision,
    o real, p float(7, 2), q bit, r bit(8), s char, t character(3), u national varchar(10), v nchar(4),
    w nvarchar(12), x character varying(9), y binary, z varbinary(16), aa year, ab time(6), ac datetime(0),
    ad datetime(2), ae long, af long varbinary, ag text(20), ah text(300), ai blob(70000), aj geometrycollection,
    ak point, al enum('A ', '\n', 'back\slash', "double"), am varchar(5) character set binary,
    an text charset binary, ao char(3) byte, ap varchar(4) binary, aq set('x') character set latin1 collate latin1_bin,
    ar timestamp, as_ timestamp null on update now(), at_ date default '2020-01-01', au float4, av float8,
    aw national char varying (3), ax varchar(7) ascii, ay double(8, 3), az nchar varchar(5),
    ba decimal(0), bb decimal(0, 0) unsigned, bc int(0) zerofill
) DEFAULT CHARACTER SET = utf8mb4;

CREATE TABLE defaults (
    a INT DEFAULT (NULL),
    b INT DEFAULT -5,
    c INT DEFAULT (1 + 2) COMMENT 'three',
    d CHAR(36) DEFAULT (UUID()) UNIQUE,
    e VARCHAR(10) DEFAULT N'q' NOT NULL COMMENT '',
    f VARCHAR(10) DEFAULT _utf8mb4'x' COLLATE utf8mb4_bin,
    g VARBINARY(4) DEFAULT 0x1F,
    h BIT(3) DEFAULT b'101',
    i DATE DEFAULT (CURRENT_DATE),
    j INT NULL DEFAULT NULL,
    k INT NOT NULL NULL,
    l DATETIME DEFAULT NOW() ON UPDATE NOW(),
    m INT COMMENT 'first' DEFAULT 1 COMMENT 'last',
    n INT INVISIBLE DEFAULT 4,
    o VARCHAR(4) DEFAULT "it's",
    q JSON DEFAULT (JSON_ARRAY())
) ROW_FORMAT=DYNAMIC, COMMENT 'one', COMMENT = 'two' STATS_PERSISTENT 1;

-- next
CREATE TABLE notes LIKE posts;
CREATE TABLE people (LIKE users);
CREATE TABLE IF NOT EXISTS people LIKE posts;
CREATE TABLE log (
    day DATE NOT NULL,
    line VARCHAR(20)
) PARTITION BY RANGE (YEAR(day)) (
    PARTITION p0 VALUES LESS THAN (2000),
    PARTITION p1 VALUES LESS THAN (2010),
    PARTITION p2 VALUES LESS THAN (2020),
    PARTITION p3 VALUES LESS THAN MAXVALUE
);
ALTER TABLE log TRUNCATE PARTITION p0, p1;
ALTER TABLE log REORGANIZE PARTITION p0, p1 INTO (PARTITION p1 VALUES LESS THAN (2010));
ALTER TABLE log ALGORITHM=INPLACE, LOCK=NONE, DROP PARTITION p1, p2;
RENAME TABLE notes TO memos, people TO persons;
DROP TABLE IF EXISTS nothing, memos CASCADE;
