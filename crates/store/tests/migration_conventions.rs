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
        } else if c == '\'' && is_escape_string(&current) {
            // E'...': a backslash escapes the next character, quotes included.
            let mut end = rest.len();
            let mut chars = rest.char_indices().skip(1);
            while let Some((i, c)) = chars.next() {
                match c {
                    '\\' => {
                        chars.next();
                    }
                    '\'' => {
                        end = i + 1;
                        break;
                    }
                    _ => {}
                }
            }
            current.push_str(&rest[..end]);
            rest = &rest[end..];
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

/// Whether a quote after `before` opens an escape string: `E` or `e` that is
/// not the end of a longer word.
fn is_escape_string(before: &str) -> bool {
    let mut back = before.chars().rev();
    matches!(back.next(), Some('E' | 'e'))
        && !back
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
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

/// The identifier-like tokens of `statement`, upper-cased, strings included:
/// `set_config('lock_timeout', '0', false)` gives `SET_CONFIG LOCK_TIMEOUT 0 FALSE`.
fn tokens(statement: &str) -> Vec<String> {
    statement
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|token| !token.is_empty())
        .map(str::to_ascii_uppercase)
        .collect()
}

/// Whether `statement` changes the migration session's lock or statement
/// timeout, which `store::migrate` sets and every migration must keep
/// (`DISCARD ALL` resets them too).
fn voids_session_timeouts(statement: &str) -> bool {
    const TIMEOUTS: [&str; 2] = ["LOCK_TIMEOUT", "STATEMENT_TIMEOUT"];
    let tokens = tokens(statement);
    tokens.iter().enumerate().any(|(i, token)| {
        let next = |skip: usize| tokens.get(i + skip).map(String::as_str);
        match token.as_str() {
            "SET" => {
                let scoped = matches!(next(1), Some("SESSION" | "LOCAL"));
                next(if scoped { 2 } else { 1 }).is_some_and(|name| TIMEOUTS.contains(&name))
            }
            "RESET" => next(1).is_some_and(|name| name == "ALL" || TIMEOUTS.contains(&name)),
            // set_config('lock_timeout', ...) or set_config(setting_name => 'lock_timeout', ...)
            "SET_CONFIG" => {
                let named = next(1) == Some("SETTING_NAME");
                next(if named { 2 } else { 1 }).is_some_and(|name| TIMEOUTS.contains(&name))
            }
            "DISCARD" => next(1) == Some("ALL"),
            _ => false,
        }
    })
}

/// What is wrong with a migration file, if anything.
fn violations(sql: &str) -> Vec<String> {
    let statements = statements(sql);
    let mut found = Vec::new();
    for statement in &statements {
        if voids_session_timeouts(statement) {
            found.push(format!(
                "keep the session's lock_timeout and statement_timeout: {statement}"
            ));
        }
    }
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

#[test]
fn migrations_keep_the_session_timeouts() {
    for sql in [
        "SET lock_timeout = 0;",
        "SET SESSION statement_timeout TO 0;",
        "SET LOCAL lock_timeout='0';",
        "RESET ALL;",
        "RESET statement_timeout;",
        "SELECT set_config('lock_timeout', '0', false);",
        "SELECT pg_catalog.set_config('statement_timeout', '0', false);",
        "DO $$ BEGIN PERFORM set_config('lock_timeout', '0', true); END $$;",
        "SELECT set_config(setting_name => 'statement_timeout', new_value => '0', is_local => false);",
        "DISCARD ALL;",
    ] {
        assert_eq!(violations(sql).len(), 1, "{sql}");
    }
    // The header pg_dump writes.
    assert_eq!(
        violations(
            "SET statement_timeout = 0;\nSET lock_timeout = 0;\nSET client_encoding = 'UTF8';\n"
        )
        .len(),
        2
    );
    assert_eq!(violations("SET search_path = public;\n"), NONE);
    assert_eq!(violations("DISCARD PLANS;\n"), NONE);
    assert_eq!(violations("-- SET lock_timeout = 0\nSELECT 1;\n"), NONE);
}

#[test]
fn escape_strings_keep_their_quoted_semicolons() {
    assert_eq!(
        statements(r"SELECT E'it\'s; fine'; SELECT e'\\'; SELECT 1"),
        [r"SELECT E'it\'s; fine'", r"SELECT e'\\'", "SELECT 1"]
    );
}
