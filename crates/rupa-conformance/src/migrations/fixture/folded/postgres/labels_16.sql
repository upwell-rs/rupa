-- Apart from labels.sql: PostgreSQL 15 and older can't run this syntax.

CREATE TABLE t (a text);
CREATE INDEX ON t ((json_object('a': a RETURNING jsonb)));
DROP INDEX t_json_object_idx;
CREATE INDEX ON t ((a IS JSON));
DROP INDEX t_expr_idx;
