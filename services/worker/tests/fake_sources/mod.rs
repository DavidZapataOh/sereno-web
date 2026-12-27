//! A local server that answers as datos.gov.co and the Superfinanciera do.

use std::{
    collections::BTreeMap,
    fmt::Write as _,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use time::Date;
use tokio::net::TcpListener;
use worker::official_rates::Sources;

pub type Periods = Vec<(Date, Date, &'static str)>;

/// What each source has published. `None` while it is down.
#[derive(Default)]
pub struct World {
    pub listed: Option<Periods>,
    pub certified: Option<Periods>,
    pub asked: usize,
    /// The day the Superfinanciera answers without success.
    pub wrong_on: Option<Date>,
}

pub type Shared = Arc<Mutex<World>>;

async fn datos_abiertos(
    State(world): State<Shared>,
    Query(query): Query<BTreeMap<String, String>>,
) -> Response {
    let mut world = world.lock().expect("not poisoned");
    world.asked += 1;
    let Some(periods) = &world.listed else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let since = query["$where"]
        .strip_prefix("vigenciahasta >= '")
        .and_then(|rest| rest.strip_suffix('\''))
        .expect("the documented query");
    let rows: Vec<String> = periods
        .iter()
        .filter(|(_, until, _)| until.to_string().as_str() >= since)
        .map(|(from, until, value)| {
            format!(
                r#"{{"valor":"{value}","unidad":"COP","vigenciadesde":"{from}T00:00:00.000","vigenciahasta":"{until}T00:00:00.000"}}"#
            )
        })
        .collect();
    format!("[{}]", rows.join("\n,")).into_response()
}

async fn superfinanciera(State(world): State<Shared>, body: String) -> Response {
    let mut world = world.lock().expect("not poisoned");
    world.asked += 1;
    let Some(periods) = &world.certified else {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    };
    let day = body
        .split_once("<tcrmQueryAssociatedDate>")
        .and_then(|(_, rest)| rest.split_once('<'))
        .expect("the documented request")
        .0;
    if world.wrong_on.is_some_and(|wrong| wrong.to_string() == day) {
        return "<return><success>false</success></return>".into_response();
    }
    // As the real one, it falls back to the nearest earlier rate.
    let (from, until, value) = periods
        .iter()
        .rfind(|(from, ..)| from.to_string().as_str() <= day)
        .expect("a rate before");
    let mut xml = String::from(
        r#"<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"><soap:Body><ns2:queryTCRMResponse xmlns:ns2="http://action.trm.services.generic.action.superfinanciera.nexura.sc.com.co/"><return>"#,
    );
    write!(
        xml,
        "<id>1</id><unit>COP</unit><validityFrom>{from}T00:00:00-05:00</validityFrom><validityTo>{until}T00:00:00-05:00</validityTo><value>{value}</value><success>true</success></return></ns2:queryTCRMResponse></soap:Body></soap:Envelope>"
    )
    .expect("write to a string");
    xml.into_response()
}

/// Starts it with both sources down.
pub async fn serve() -> (Sources, Shared) {
    let world = Shared::default();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("address");
    let router = Router::new()
        .route("/list", get(datos_abiertos))
        .route("/service", post(superfinanciera))
        .with_state(Arc::clone(&world));
    tokio::spawn(async move { axum::serve(listener, router).await });
    let sources = Sources::new(
        &format!("http://{address}/list"),
        &format!("http://{address}/service"),
    )
    .expect("client");
    (sources, world)
}
