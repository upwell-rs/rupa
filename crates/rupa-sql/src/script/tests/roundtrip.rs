//! Generated scripts, from a fixed-seed generator, so failures reproduce.

use super::*;

const FRAGMENTS: [&str; 10] = [
    "SELECT 'a;b'",
    "SELECT \"c;\"\"d\"",
    "SELECT `e;``f` FROM t",
    "INSERT INTO t VALUES ('g'';h', 'i\\\\;j')",
    "SELECT 1 /* ; */ + 2",
    "SELECT 3 -- ;\n+ 4",
    "SELECT 5 # ;\n+ 6",
    "CREATE TRIGGER t BEFORE INSERT ON a FOR EACH ROW SET NEW.x = CONCAT(NEW.x, ';')",
    "CREATE TABLE u (a INT) /*!50100 COMMENT 'k;' */",
    "SELECT 5--1",
];
const SEPARATORS: [&str; 4] = [";", ";\n", "; ;\t", ";;\n\n"];
const ALPHABET: &[u8] = b"'\"`;-#/*!\\ \nabE$()DELIMITER";

/// A xorshift generator; quality is irrelevant, reproducibility is not.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;

        usize::try_from(self.0 % n as u64).expect("below n")
    }
}

#[test]
fn joined_fragments_split_back_into_the_same_fragments() {
    let mut rng = Rng(0x5eed);

    for _ in 0..500 {
        let picked: Vec<&str> = (0..1 + rng.below(6))
            .map(|_| FRAGMENTS[rng.below(FRAGMENTS.len())])
            .collect();
        let mut sql = String::new();

        for fragment in &picked {
            sql.push_str(fragment);
            sql.push_str(SEPARATORS[rng.below(SEPARATORS.len())]);
        }

        let split = split(&sql, MYSQL).expect("valid script");
        let trimmed: Vec<&str> = split.iter().map(|s| s.trim()).collect();

        assert_eq!(trimmed, picked, "{sql}");
    }
}

#[test]
fn delimited_bodies_split_back_into_the_same_bodies() {
    let mut rng = Rng(0xde11);

    for _ in 0..200 {
        let bodies: Vec<String> = (0..1 + rng.below(4))
            .map(|_| {
                let inner: Vec<&str> = (0..1 + rng.below(3))
                    .map(|_| FRAGMENTS[rng.below(FRAGMENTS.len())])
                    .collect();

                format!("CREATE PROCEDURE p() BEGIN {}; END", inner.join("; "))
            })
            .collect();
        let sql = format!("DELIMITER $$\n{}$$\nDELIMITER ;\n", bodies.join("$$\n"));
        let split = split(&sql, MYSQL).expect("valid script");
        let trimmed: Vec<&str> = split.iter().map(|s| s.trim()).collect();

        assert_eq!(trimmed, bodies, "{sql}");
    }
}

#[test]
fn arbitrary_input_never_panics_and_splits_into_ordered_slices() {
    let mut rng = Rng(0xf022);
    let grammars = [MYSQL, MYSQL_LITERAL, Grammar::Postgres, Grammar::Sqlite];

    for _ in 0..5000 {
        let sql: String = (0..rng.below(40))
            .map(|_| char::from(ALPHABET[rng.below(ALPHABET.len())]))
            .collect();

        for grammar in grammars {
            let Ok(script) = Script::parse(&sql, grammar) else {
                continue;
            };
            let mut next = 0;

            for range in script.ranges() {
                assert!(range.start >= next && range.end <= sql.len(), "{sql:?}");

                next = range.end;
            }
        }
    }
}
