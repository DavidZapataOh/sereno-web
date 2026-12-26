use sqlx::postgres::PgSslMode;
use store::{ConfigError, Rds, Target};

fn lookup<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        vars.iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| (*value).to_owned())
    }
}

const RDS_VARS: [(&str, &str); 4] = [
    (
        "DATABASE_HOST",
        "sereno-staging.abcdefghijkl.us-east-1.rds.amazonaws.com",
    ),
    ("DATABASE_PORT", "5432"),
    ("DATABASE_NAME", "sereno"),
    ("DATABASE_USER", "app_api"),
];

#[test]
fn rds_target_comes_from_the_host_environment_contract() {
    let target = Target::from_lookup(lookup(&RDS_VARS)).expect("complete contract");
    assert_eq!(
        target,
        Target::Rds(Rds {
            host: "sereno-staging.abcdefghijkl.us-east-1.rds.amazonaws.com".into(),
            port: 5432,
            database: "sereno".into(),
            user: "app_api".into(),
        })
    );
}

#[test]
fn a_url_wins_over_the_rds_contract() {
    let mut vars = RDS_VARS.to_vec();
    vars.push((
        "DATABASE_URL",
        "postgres://sereno:sereno@localhost:5432/sereno",
    ));
    assert_eq!(
        Target::from_lookup(lookup(&vars)).expect("url"),
        Target::Url("postgres://sereno:sereno@localhost:5432/sereno".into())
    );
}

#[test]
fn a_missing_variable_is_named() {
    for missing in [
        "DATABASE_HOST",
        "DATABASE_PORT",
        "DATABASE_NAME",
        "DATABASE_USER",
    ] {
        let vars: Vec<_> = RDS_VARS
            .into_iter()
            .filter(|(key, _)| *key != missing)
            .collect();
        let error = Target::from_lookup(lookup(&vars)).expect_err(missing);
        assert!(
            matches!(error, ConfigError::Missing(name) if name == missing),
            "{error}"
        );
    }
}

#[test]
fn a_port_that_is_not_a_number_is_rejected() {
    let mut vars = RDS_VARS.to_vec();
    vars[1] = ("DATABASE_PORT", "54x2");
    assert!(matches!(
        Target::from_lookup(lookup(&vars)),
        Err(ConfigError::InvalidPort)
    ));
}

#[test]
fn rds_connections_verify_the_server_certificate_and_name() {
    let Target::Rds(rds) = Target::from_lookup(lookup(&RDS_VARS)).expect("rds") else {
        panic!("expected the RDS target");
    };
    let options = rds.connect_options();
    assert!(matches!(options.get_ssl_mode(), PgSslMode::VerifyFull));
    assert_eq!(
        options.get_host(),
        "sereno-staging.abcdefghijkl.us-east-1.rds.amazonaws.com"
    );
    assert_eq!(options.get_port(), 5432);
    assert_eq!(options.get_database(), Some("sereno"));
    assert_eq!(options.get_username(), "app_api");
}
