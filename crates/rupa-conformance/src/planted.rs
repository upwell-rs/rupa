//! Operators planted on the PostgreSQL search path to prove that rupa's SQL
//! never calls one: the migration runner's catalog queries and the
//! comparisons of named enum types. Each records its call and then
//! answers, `||` as the real one does. They cost so little that the planner
//! tries them before a condition's other operators.

use std::fmt::Write as _;

/// The SQL types of the planted operators' operands, each pair of them
/// getting every planted operator.
#[derive(Debug, Clone, Copy)]
pub struct Operands<'a>(pub &'a [&'a str]);

/// The results of the planted operators: the SQL type each returns, its
/// answer, and the operators that return it.
const RESULTS: &str = "
    ('boolean', 'false', ARRAY['=', '<>', '<', '>', '<=', '>=', '~', '!~']),
    ('bigint', '0', ARRAY['+', '-']),
    ('text', 'l::text || r::text', ARRAY['||'])";

/// How many times a planted operator ran.
pub const PLANTED_CALLS: &str = "SELECT count(*) FROM public.planted_calls";

/// The statements that drop what a plant made, if it is there; inside a
/// block that declares `kinds`, `l`, `r` and `result`.
const DROP_PLANTED: &str = r#"FOREACH result IN ARRAY ARRAY['boolean', 'bigint', 'text'] LOOP
        FOREACH l IN ARRAY kinds LOOP
            FOREACH r IN ARRAY kinds LOOP
                EXECUTE pg_catalog.format(
                    'DROP FUNCTION IF EXISTS public.planted_%s(%s, %s) CASCADE',
                    result, l, r
                );
            END LOOP;
        END LOOP;
    END LOOP;

    DROP TABLE IF EXISTS public.planted_calls;"#;

impl Operands<'_> {
    /// The types as a PostgreSQL text array literal.
    fn array(self) -> String {
        let mut out = String::from("ARRAY[");

        for (n, ty) in self.0.iter().enumerate() {
            if n > 0 {
                out.push_str(", ");
            }

            let _ = write!(out, "'{}'", ty.replace('\'', "''"));
        }

        out.push(']');

        out
    }

    /// One statement that plants the operators in `public`, which is on the
    /// search path, with the table their calls go to.
    pub fn plant(self) -> String {
        format!(
            r#"DO $do$
DECLARE
    kinds text[] := {kinds};
    l text;
    r text;
    result text;
    answer text;
    operators text[];
    operator text;
BEGIN
    {DROP_PLANTED}

    CREATE TABLE public.planted_calls (left_type text, right_type text);

    FOR result, answer, operators IN SELECT * FROM (VALUES {RESULTS}) AS planted LOOP
        FOREACH l IN ARRAY kinds LOOP
            FOREACH r IN ARRAY kinds LOOP
                EXECUTE pg_catalog.format(
                    'CREATE FUNCTION public.planted_%s(l %s, r %s) RETURNS %s COST 0.0001 LANGUAGE plpgsql AS
                     $$BEGIN INSERT INTO public.planted_calls VALUES (%L, %L); RETURN %s; END$$',
                    result, l, r, result, l, r, answer
                );

                FOREACH operator IN ARRAY operators LOOP
                    EXECUTE pg_catalog.format(
                        'CREATE OPERATOR public.%s (LEFTARG = %s, RIGHTARG = %s, FUNCTION = public.planted_%s)',
                        operator, l, r, result
                    );
                END LOOP;
            END LOOP;
        END LOOP;
    END LOOP;
END
$do$"#,
            kinds = self.array()
        )
    }

    /// One statement that drops what [`plant`](Self::plant) made, if it is
    /// there.
    pub fn unplant(self) -> String {
        format!(
            r#"DO $do$
DECLARE
    kinds text[] := {kinds};
    l text;
    r text;
    result text;
BEGIN
    {DROP_PLANTED}
END
$do$"#,
            kinds = self.array()
        )
    }
}
