//! A migrated Postgres for tests, configured like RDS.

use std::time::Duration;

use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use testcontainers::{
    ContainerAsync, GenericBuildableImage, ImageExt as _,
    runners::{AsyncBuilder as _, AsyncRunner as _},
};
use testcontainers_modules::postgres::Postgres;

/// The image `compose.yaml` builds; its base is pinned by digest in the Dockerfile.
const IMAGE: &str = "sereno-postgres";
const TAG: &str = "local";
const DOCKERFILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../infra/local/postgres/Dockerfile"
);

/// The local stack's Postgres, as long as it is kept.
pub type Container = ContainerAsync<Postgres>;

/// Starts the local stack's Postgres image (`pg_partman`, `pg_cron`
/// preloaded) with the compose service's flags, runs [`crate::MIGRATOR`], and
/// returns a pool of `pool_size` connections built from
/// [`crate::connect_options`] that waits at most 30 s for a connection, so
/// many containers starting at once under nextest do not time out.
///
/// # Panics
///
/// Panics when Docker cannot build or start the image, or the migrations fail.
pub async fn database(pool_size: u32) -> (Container, PgPool) {
    let (container, options) = server().await;
    let pool = PgPoolOptions::new()
        .max_connections(pool_size)
        .acquire_timeout(Duration::from_secs(30))
        .connect_with(options)
        .await
        .expect("connect");
    crate::MIGRATOR.run(&pool).await.expect("migrate");
    (container, pool)
}

/// A pool like `admin`'s, a superuser's, whose sessions act as `role`: row
/// security and grants do not apply to a superuser.
///
/// # Panics
///
/// Panics when the database cannot be reached or has no such role.
pub async fn pool_as(admin: &PgPool, role: &str, pool_size: u32) -> PgPool {
    let options = PgConnectOptions::clone(&admin.connect_options()).options([("role", role)]);
    PgPoolOptions::new()
        .max_connections(pool_size)
        .acquire_timeout(Duration::from_secs(30))
        .connect_with(options)
        .await
        .expect("connect as the role")
}

/// Starts the image like [`database`] but migrates nothing, and returns the
/// superuser's connect options.
///
/// # Panics
///
/// Panics when Docker cannot build or start the image.
pub async fn server() -> (Container, PgConnectOptions) {
    // Test processes build the image concurrently and all but one can lose
    // the race to tag it; a retry finds every layer cached. The built image is
    // started through the Postgres module, which knows when it is ready.
    for attempt in 1..=3 {
        let built = GenericBuildableImage::new(IMAGE, TAG)
            .with_dockerfile(DOCKERFILE)
            .build_image()
            .await;
        match built {
            Ok(_) => break,
            Err(_) if attempt < 3 => {}
            Err(err) => panic!("build the local Postgres image: {err}"),
        }
    }
    let container = Postgres::default()
        .with_db_name("sereno")
        .with_user("sereno")
        .with_password("sereno")
        .with_name(IMAGE)
        .with_tag(TAG)
        .with_cmd([
            "-c",
            "fsync=off",
            "-c",
            "shared_preload_libraries=pg_cron,pg_stat_statements",
            "-c",
            "cron.database_name=sereno",
        ])
        .start()
        .await
        .expect("start postgres");
    let url = format!(
        "postgres://sereno:sereno@{}:{}/sereno",
        container.get_host().await.expect("host"),
        container.get_host_port_ipv4(5432).await.expect("port"),
    );
    (container, crate::connect_options(&url).expect("valid url"))
}
