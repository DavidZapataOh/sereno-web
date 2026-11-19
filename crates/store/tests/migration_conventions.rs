//! Rules every file in `migrations/` follows, so that a migration that stops
//! halfway can simply run again. See CONTRIBUTING.md, "Database migrations".

use std::{fs, path::Path};

const NO_TRANSACTION: &str = "-- no-transaction";
const NONE: [String; 0] = [];

/// The statements of `sql`, without comments, whitespace-trimmed. Knows
/// enough of PostgreSQL's lexical rules (comments, quoted strings and
/// identifiers, dollar quoting) to find the semicolons that end statements.
fn statements(sql: &str) -> Vec<String> {
    let mut statements = Vec::new();
    let mut current = String::new();
    let mut rest = sql;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("--") {
            rest = after.find('\n').map_or("", |end| &after[end..]);
        } else if let Some(after) = rest.strip_prefix("/*") {
            rest = after.find("*/").map_or("", |end| &after[end + 2..]);
            current.push(' ');
        } else if c == '\'' || c == '"' {
            let end = rest[1..].find(c).map_or(rest.len(), |end| end + 2);
            current.push_str(&rest[..end]);
            rest = &rest[end..];
        } else if let Some(tag) = dollar_tag(rest) {
            let body = &rest[tag.len()..];
            let end = body
                .find(tag)
                .map_or(rest.len(), |end| tag.len() + end + tag.len());
            current.push_str(&rest[..end]);
            rest = &rest[end..];
        } else if c == ';' {
            statements.push(std::mem::take(&mut current));
            rest = &rest[1..];
        } else {
            current.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    statements.push(current);
    statements
        .into_iter()
        .map(|statement| statement.trim().to_owned())
        .filter(|statement| !statement.is_empty())
        .collect()
}

/// `$$` or `$tag$` at the start of `sql`.
fn dollar_tag(sql: &str) -> Option<&str> {
    let after = sql.strip_prefix('$')?;
    let end = after.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))?;
    (after[end..].starts_with('$') && !after.starts_with(|c: char| c.is_ascii_digit()))
        .then(|| &sql[..end + 2])
}

fn words(statement: &str) -> Vec<String> {
    statement
        .split_whitespace()
        .map(str::to_ascii_uppercase)
        .collect()
}

/// What is wrong with a migration file, if anything.
fn violations(sql: &str) -> Vec<String> {
    let statements = statements(sql);
    let mut found = Vec::new();
    if sql.starts_with(NO_TRANSACTION) {
        // PostgreSQL runs a query string of several statements as one implicit
        // transaction, where CONCURRENTLY and COMMIT are refused.
        if statements.len() != 1 {
            found.push(format!(
                "a {NO_TRANSACTION} file holds exactly one statement, not {}",
                statements.len()
            ));
        }
        for statement in &statements {
            let words = words(statement);
            let concurrent_index = words.windows(2).any(|w| w == ["INDEX", "CONCURRENTLY"]);
            if concurrent_index && words.windows(3).any(|w| w == ["IF", "NOT", "EXISTS"]) {
                found.push(
                    "IF NOT EXISTS keeps the INVALID index a failed build leaves; the runner drops it so the build can run again"
                        .into(),
                );
            }
        }
    } else if statements
        .iter()
        .any(|statement| words(statement).iter().any(|word| word == "CONCURRENTLY"))
    {
        found.push(format!(
            "CONCURRENTLY cannot run inside a transaction: start the file with {NO_TRANSACTION}"
        ));
    }
    found
}

#[test]
fn concurrent_index_migrations_are_retry_safe() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut problems = Vec::new();
    for entry in fs::read_dir(&dir).expect("migrations directory") {
        let path = entry.expect("entry").path();
        let sql = fs::read_to_string(&path).expect("migration file");
        for violation in violations(&sql) {
            problems.push(format!("{}: {violation}", path.display()));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn the_rules_reject_what_cannot_run_again() {
    // Two statements in one implicit transaction: PostgreSQL refuses both.
    assert_eq!(
        violations(
            "-- no-transaction\nDROP INDEX CONCURRENTLY IF EXISTS a_idx;\nCREATE INDEX CONCURRENTLY a_idx ON a (b);\n"
        )
        .len(),
        1
    );
    assert_eq!(
        violations("-- no-transaction\nCREATE INDEX CONCURRENTLY IF NOT EXISTS a_idx ON a (b);\n")
            .len(),
        1
    );
    assert_eq!(
        violations("CREATE INDEX CONCURRENTLY a_idx ON a (b);\n").len(),
        1
    );

    assert_eq!(
        violations("-- no-transaction\nCREATE INDEX CONCURRENTLY a_idx ON a (b);\n"),
        NONE
    );
    assert_eq!(
        violations(
            "-- no-transaction\n-- Backfills in batches; a semicolon in a comment; is not a statement.\n\
             DO $$\nBEGIN\n  LOOP\n    UPDATE a SET c = 'x;y' WHERE id IN (SELECT id FROM a WHERE c IS NULL LIMIT 1000);\n    \
             EXIT WHEN NOT FOUND;\n    COMMIT;\n  END LOOP;\nEND\n$$;\n"
        ),
        NONE
    );
    // "concurrently" inside a string or a comment is no index build.
    assert_eq!(
        violations("-- built concurrently later\nSELECT 'concurrently';\n"),
        NONE
    );
}

#[test]
fn statements_split_on_semicolons_outside_quotes_and_comments() {
    assert_eq!(
        statements(
            "SELECT ';' /* ; */; DO $body$ BEGIN PERFORM 1; END $body$; -- ;\n SELECT \"a;b\""
        ),
        [
            "SELECT ';'",
            "DO $body$ BEGIN PERFORM 1; END $body$",
            "SELECT \"a;b\""
        ]
    );
}
