//! `api migrate`. Postgres runs in a container (`store::testing`): needs a Docker daemon.

use std::process::{Command, Output};

use sqlx::PgPool;

fn api(args: &[&str], database_url: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_api"))
        .args(args)
        .env("DATABASE_URL", database_url)
        .env_remove("SERENO_ENV")
        .output()
        .expect("run the api")
}

#[tokio::test]
async fn migrate_applies_every_migration_and_exits() {
    let (_container, options) = store::testing::server().await;
    let url = format!(
        "postgres://sereno:sereno@{}:{}/sereno",
        options.get_host(),
        options.get_port()
    );

    for _ in 0..2 {
        let output = api(&["migrate"], &url);
        assert!(output.status.success(), "{output:?}");
        let latest = store::MIGRATOR
            .iter()
            .map(|m| m.version)
            .max()
            .expect("migrations");
        assert_eq!(
            String::from_utf8(output.stdout).expect("utf-8"),
            format!("the schema is at migration {latest}\n")
        );
    }

    let pool = PgPool::connect_with(options).await.expect("connect");
    let applied: i64 = sqlx::query_scalar("SELECT count(*) FROM _sqlx_migrations WHERE success")
        .fetch_one(&pool)
        .await
        .expect("history");
    assert_eq!(
        usize::try_from(applied).expect("count"),
        store::MIGRATOR
            .iter()
            .filter(|m| !m.migration_type.is_down_migration())
            .count()
    );
}

#[test]
fn an_unknown_command_is_a_usage_error() {
    let output = api(&["migrate", "now"], "postgres://sereno@127.0.0.1:1/sereno");
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(output.stderr).expect("utf-8"),
        "usage: api [migrate]\n"
    );
}
