//! Trace context through Temporal headers. The end-to-end test runs the
//! Temporal dev server and Postgres in containers: needs a Docker daemon.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{Router, body::Body, extract::State, http::Request, routing::post};
use opentelemetry::{
    Context,
    trace::{SpanContext, SpanId, SpanKind, TraceContextExt as _, TraceFlags, TraceId, TraceState},
};
use opentelemetry_sdk::trace::SpanData;
use sqlx::{PgPool, postgres::PgPoolOptions};
use telemetry::{
    Environment, TelemetryConfig, TestTelemetry, db,
    http::http_trace_layer,
    temporal::{self, HEADER_KEY},
};
use temporalio_client::{
    Client, ClientOptions, Connection, ConnectionOptions, WorkflowGetResultOptions,
    WorkflowStartOptions,
};
use temporalio_common::protos::temporal::api::common::v1::{Header, Payload};
use temporalio_macros::{activities, workflow, workflow_methods};
use temporalio_sdk::{
    ActivityOptions, Runtime, Worker, WorkerOptions, WorkflowContext, WorkflowResult,
    activities::{ActivityContext, ActivityError},
    runtime::RuntimeOptions,
    workflow_interceptors::{
        CancellableWorkflowOutboundFuture, ExecuteWorkflowInput, ExecuteWorkflowResult,
        ScheduleActivityInput, ScheduleActivityResult, WorkflowInterceptor,
        WorkflowInterceptorConstructor, WorkflowInterceptorContext, WorkflowInterceptorFuture,
        WorkflowNext,
    },
};
use testcontainers::{
    ContainerAsync, GenericImage, ImageExt as _,
    core::{IntoContainerPort as _, WaitFor},
    runners::AsyncRunner as _,
};
use testcontainers_modules::postgres::Postgres;
use tower::ServiceExt as _;
use tracing::{Instrument as _, Span};
use tracing_opentelemetry::OpenTelemetrySpanExt as _;

/// The image `compose.yaml` runs for local development.
const TEMPORAL_TAG: &str =
    "1.10.1@sha256:b228dadf9cdb6c7c02a1394b89dd76f827aac9760e458fce42f0899a10141225";
/// The image the local stack builds on (`infra/local/postgres/Dockerfile`).
const POSTGRES_TAG: &str =
    "18@sha256:2ea8630df176ad090ec92136dee850397c5af8781e4bcf2e4162593691c61bbc";
const TASK_QUEUE: &str = "probe";
const TRACE_ID: &str = "4bf92f3577b34da6a3ce929d0e0e4736";
const SPAN_ID: &str = "00f067aa0ba902b7";
const TRACEPARENT: &str = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";

#[expect(clippy::unwrap_used, reason = "fixture built from constants")]
fn config() -> TelemetryConfig {
    TelemetryConfig {
        service_name: "worker",
        service_version: "1.2.3",
        environment: Environment::Local,
        otlp_endpoint: "http://127.0.0.1:4317".parse().unwrap(),
        sentry_dsn: None,
    }
}

#[expect(clippy::unwrap_used, reason = "fixture built from constants")]
fn remote_context() -> Context {
    Context::new().with_remote_span_context(SpanContext::new(
        TraceId::from_hex(TRACE_ID).unwrap(),
        SpanId::from_hex(SPAN_ID).unwrap(),
        TraceFlags::SAMPLED,
        true,
        TraceState::default(),
    ))
}

/// The header as Temporal's Go, TypeScript and Python interceptors write it.
fn foreign_headers(json: &str) -> HashMap<String, Payload> {
    let payload = Payload {
        metadata: HashMap::from([("encoding".to_owned(), b"json/plain".to_vec())]),
        data: json.as_bytes().to_vec(),
        ..Payload::default()
    };
    HashMap::from([(HEADER_KEY.to_owned(), payload)])
}

fn finished(t: &TestTelemetry) -> Vec<SpanData> {
    t.flush();
    t.spans.get_finished_spans().expect("read spans")
}

fn span_named<'a>(spans: &'a [SpanData], name: &str) -> &'a SpanData {
    spans
        .iter()
        .find(|span| span.name == name)
        .unwrap_or_else(|| panic!("no span {name} in {spans:#?}"))
}

fn count(spans: &[SpanData], name: &str) -> usize {
    spans.iter().filter(|span| span.name == name).count()
}

#[test]
fn inject_writes_the_w3c_traceparent_as_a_json_map() {
    let _t = telemetry::init_for_test(config());

    let headers = temporal::inject_headers(&remote_context());

    assert_eq!(HEADER_KEY, "_tracer-data");
    assert_eq!(headers.keys().collect::<Vec<_>>(), [HEADER_KEY]);
    let payload = &headers[HEADER_KEY];
    assert_eq!(
        payload.metadata.get("encoding").map(Vec::as_slice),
        Some(b"json/plain".as_slice())
    );
    let map: HashMap<String, String> =
        serde_json::from_slice(&payload.data).expect("JSON string map");
    assert_eq!(
        map,
        HashMap::from([
            ("traceparent".to_owned(), TRACEPARENT.to_owned()),
            ("tracestate".to_owned(), String::new()),
        ])
    );
}

#[test]
fn only_w3c_context_travels_whatever_the_global_propagator() {
    // No telemetry installed: the global propagator is the no-op one.
    let headers = temporal::inject_headers(&remote_context());

    assert_eq!(headers.keys().collect::<Vec<_>>(), [HEADER_KEY]);
    let cx = temporal::extract_context(&headers);
    assert_eq!(cx.span().span_context().trace_id().to_string(), TRACE_ID);
}

#[test]
fn an_empty_context_injects_no_header() {
    let _t = telemetry::init_for_test(config());

    assert!(temporal::inject_headers(&Context::new()).is_empty());
}

#[test]
fn extract_reads_the_header_other_sdks_write() {
    let _t = telemetry::init_for_test(config());

    let cx = temporal::extract_context(&foreign_headers(&format!(
        r#"{{"traceparent":"{TRACEPARENT}"}}"#
    )));

    let span = cx.span();
    let span_context = span.span_context();
    assert_eq!(span_context.trace_id().to_string(), TRACE_ID);
    assert_eq!(span_context.span_id().to_string(), SPAN_ID);
    assert!(span_context.is_remote());
    assert!(span_context.is_sampled());
}

#[test]
fn missing_or_malformed_header_extracts_an_empty_context() {
    let _t = telemetry::init_for_test(config());

    for headers in [
        HashMap::new(),
        foreign_headers("not json"),
        foreign_headers(r#"{"traceparent":"garbage"}"#),
    ] {
        let cx = temporal::extract_context(&headers);
        assert!(!cx.span().span_context().is_valid(), "{headers:?}");
    }
}

#[test]
fn workflow_context_records_a_completed_span_unless_replaying() {
    let t = telemetry::init_for_test(config());
    let headers = temporal::inject_headers(&remote_context());

    let replayed = temporal::workflow_context("ProbeWorkflow", &headers, true);
    assert_eq!(
        replayed.span().span_context().span_id().to_string(),
        SPAN_ID
    );
    assert!(finished(&t).is_empty(), "a replay records nothing");

    let recorded = temporal::workflow_context("ProbeWorkflow", &headers, false);

    let spans = finished(&t);
    assert_eq!(spans.len(), 1, "ended without being dropped: {spans:#?}");
    let span = &spans[0];
    assert_eq!(span.name, "workflow ProbeWorkflow");
    assert_eq!(span.span_kind, SpanKind::Server);
    assert_eq!(span.span_context.trace_id().to_string(), TRACE_ID);
    assert_eq!(span.parent_span_id.to_string(), SPAN_ID);
    assert!(span.parent_span_is_remote);
    assert_eq!(
        recorded.span().span_context().span_id(),
        span.span_context.span_id()
    );
}

#[test]
fn a_disabled_workflow_span_still_hands_on_the_header_context() {
    let headers = temporal::inject_headers(&remote_context());

    // No subscriber records the span, as when its level is filtered out.
    let cx =
        tracing::subscriber::with_default(tracing::subscriber::NoSubscriber::default(), || {
            temporal::workflow_context("ProbeWorkflow", &headers, false)
        });

    assert_eq!(cx.span().span_context().span_id().to_string(), SPAN_ID);
    assert_eq!(cx.span().span_context().trace_id().to_string(), TRACE_ID);
}

#[test]
fn activity_span_continues_the_header_trace() {
    let t = telemetry::init_for_test(config());
    let headers = temporal::inject_headers(&remote_context());

    // Under an unrelated current span: the header, not the caller, is the parent.
    let unrelated = tracing::info_span!("unrelated");
    unrelated.in_scope(|| drop(temporal::activity_span("probe_activity", &headers)));
    drop(unrelated);

    let spans = finished(&t);
    let span = span_named(&spans, "activity probe_activity");
    assert_eq!(span.span_kind, SpanKind::Server);
    assert_eq!(span.span_context.trace_id().to_string(), TRACE_ID);
    assert_eq!(span.parent_span_id.to_string(), SPAN_ID);
    assert!(span.parent_span_is_remote);
}

#[test]
fn without_a_header_the_activity_starts_its_own_trace() {
    let t = telemetry::init_for_test(config());

    let unrelated = tracing::info_span!("unrelated");
    unrelated.in_scope(|| drop(temporal::activity_span("probe_activity", &HashMap::new())));
    drop(unrelated);

    let spans = finished(&t);
    let span = span_named(&spans, "activity probe_activity");
    let unrelated = span_named(&spans, "unrelated");
    assert_eq!(span.parent_span_id, SpanId::INVALID);
    assert_ne!(
        span.span_context.trace_id(),
        unrelated.span_context.trace_id()
    );
}

#[workflow]
#[derive(Default)]
struct ProbeWorkflow;

#[workflow_methods]
impl ProbeWorkflow {
    /// Runs `probe_activity` `steps` times, one after the other: with no
    /// workflow cache, every activity after the first is scheduled by a replay.
    #[run]
    async fn run(ctx: &mut WorkflowContext<Self>, steps: u32) -> WorkflowResult<()> {
        for _ in 0..steps {
            ctx.execute_activity(
                ProbeActivities::probe_activity,
                (),
                ActivityOptions::start_to_close_timeout(Duration::from_secs(30)),
            )
            .await?;
        }
        Ok(())
    }
}

struct ProbeActivities {
    pool: PgPool,
}

#[activities]
impl ProbeActivities {
    #[activity]
    async fn probe_activity(self: Arc<Self>, ctx: ActivityContext) -> Result<(), ActivityError> {
        let span = temporal::activity_span("probe_activity", ctx.headers());
        async {
            sqlx::query("SELECT 1")
                .execute(&self.pool)
                .instrument(db::span("SELECT", "probe"))
                .await
        }
        .instrument(span)
        .await?;
        Ok(())
    }
}

/// Keeps the workflow context of the start headers and hands it to every
/// activity the workflow schedules, the way a worker wires the module.
struct TracingInterceptor {
    context: RefCell<Context>,
    /// Workflow executions that ran while replaying history.
    replays: Arc<AtomicUsize>,
}

impl WorkflowInterceptor for TracingInterceptor {
    fn execute<'a>(
        &'a self,
        ctx: WorkflowInterceptorContext,
        input: ExecuteWorkflowInput,
        next: WorkflowNext<
            'a,
            ExecuteWorkflowInput,
            WorkflowInterceptorFuture<'a, ExecuteWorkflowResult>,
        >,
    ) -> WorkflowInterceptorFuture<'a, ExecuteWorkflowResult> {
        let replaying = ctx.is_replaying_history_events();
        if replaying {
            self.replays.fetch_add(1, Ordering::SeqCst);
        }
        *self.context.borrow_mut() =
            temporal::workflow_context("ProbeWorkflow", input.headers(), replaying);
        next.run(input)
    }

    fn schedule_activity(
        &self,
        _ctx: WorkflowInterceptorContext,
        mut input: ScheduleActivityInput,
        next: WorkflowNext<
            'static,
            ScheduleActivityInput,
            CancellableWorkflowOutboundFuture<ScheduleActivityResult>,
        >,
    ) -> CancellableWorkflowOutboundFuture<ScheduleActivityResult> {
        input
            .headers_mut()
            .extend(temporal::inject_headers(&self.context.borrow()));
        next.run(input)
    }
}

async fn temporal_server() -> (ContainerAsync<GenericImage>, Client) {
    let container = GenericImage::new("temporalio/temporal", TEMPORAL_TAG)
        .with_exposed_port(7233.tcp())
        .with_wait_for(WaitFor::message_on_stdout("Temporal Server:"))
        .with_cmd(["server", "start-dev", "--ip", "0.0.0.0"])
        .start()
        .await
        .expect("start temporal");
    let target = format!(
        "http://{}:{}",
        container.get_host().await.expect("host"),
        container.get_host_port_ipv4(7233).await.expect("port"),
    );
    let connection = Connection::connect(
        ConnectionOptions::new(target.parse::<url::Url>().expect("url")).build(),
    )
    .await
    .expect("connect to temporal");
    let client = Client::new(connection, ClientOptions::new("default").build()).expect("client");
    (container, client)
}

async fn postgres() -> (ContainerAsync<Postgres>, PgPool) {
    let container = Postgres::default()
        .with_tag(POSTGRES_TAG)
        .start()
        .await
        .expect("start postgres");
    let url = format!(
        "postgres://postgres:postgres@{}:{}/postgres",
        container.get_host().await.expect("host"),
        container.get_host_port_ipv4(5432).await.expect("port"),
    );
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .expect("connect");
    (container, pool)
}

/// `POST /start` runs `ProbeWorkflow` with `steps` activities to completion,
/// carrying the request's trace in the start headers.
async fn start(State((client, steps)): State<(Client, u32)>) -> &'static str {
    let header = Header {
        fields: temporal::inject_headers(&Span::current().context()),
    };
    let handle = client
        .start_workflow(
            ProbeWorkflow::run,
            steps,
            WorkflowStartOptions::new(TASK_QUEUE, "probe-1")
                .header(header)
                .build(),
        )
        .await
        .expect("start workflow");
    handle
        .get_result(WorkflowGetResultOptions::default())
        .await
        .expect("workflow result");
    "done"
}

/// Serves one `POST /start` against a worker with no workflow cache, so every
/// workflow task replays, and returns the exported spans.
async fn run_probe(t: &TestTelemetry, steps: u32) -> Vec<SpanData> {
    let ((_temporal, client), (_postgres, pool)) = tokio::join!(temporal_server(), postgres());

    let runtime = Runtime::from_current_tokio(RuntimeOptions::default()).expect("runtime");
    let replays = Arc::new(AtomicUsize::new(0));
    let options = WorkerOptions::new(TASK_QUEUE)
        .register_workflow::<ProbeWorkflow>()
        .expect("register workflow")
        .register_activities(ProbeActivities { pool })
        .workflow_interceptor(WorkflowInterceptorConstructor::new({
            let replays = Arc::clone(&replays);
            move |_| TracingInterceptor {
                context: RefCell::new(Context::new()),
                replays: Arc::clone(&replays),
            }
        }))
        .max_cached_workflows(0_usize)
        .build();
    let mut worker = Worker::new(&runtime, client.clone(), options).expect("worker");
    let shutdown = worker.shutdown_handle();

    let app = Router::new()
        .route("/start", post(start))
        .with_state((client, steps))
        .layer(http_trace_layer());
    let request = Request::post("/start")
        .body(Body::empty())
        .expect("request");
    let (response, run) = tokio::join!(
        async {
            let response = app.oneshot(request).await.expect("infallible router");
            shutdown();
            response
        },
        worker.run(),
    );
    run.expect("worker run");
    assert_eq!(response.status(), 200);
    drop(response);
    assert!(
        replays.load(Ordering::SeqCst) >= 1,
        "the workflow must have replayed"
    );
    finished(t)
}

fn trace_ids(spans: &[SpanData]) -> HashSet<TraceId> {
    spans.iter().map(|s| s.span_context.trace_id()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn one_trace_from_http_through_workflow_and_activity_to_postgres() {
    let t = telemetry::init_for_test(config());

    let spans = run_probe(&t, 1).await;

    assert_eq!(trace_ids(&spans).len(), 1, "{spans:#?}");
    for name in ["POST /start", "activity probe_activity", "SELECT probe"] {
        assert_eq!(count(&spans, name), 1, "{name} in {spans:#?}");
    }
    assert_eq!(
        count(&spans, "workflow ProbeWorkflow"),
        1,
        "replay must not duplicate spans"
    );
    let http = span_named(&spans, "POST /start");
    let workflow = span_named(&spans, "workflow ProbeWorkflow");
    let activity = span_named(&spans, "activity probe_activity");
    let query = span_named(&spans, "SELECT probe");
    assert_eq!(workflow.parent_span_id, http.span_context.span_id());
    assert_eq!(activity.parent_span_id, workflow.span_context.span_id());
    assert_eq!(query.parent_span_id, activity.span_context.span_id());
    // A completed span: it never stays open while the workflow waits.
    assert!(workflow.end_time <= activity.start_time, "{spans:#?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn activities_scheduled_after_a_replay_stay_in_the_trace() {
    let t = telemetry::init_for_test(config());

    let spans = run_probe(&t, 2).await;

    assert_eq!(trace_ids(&spans).len(), 1, "{spans:#?}");
    assert_eq!(count(&spans, "activity probe_activity"), 2, "{spans:#?}");
    assert_eq!(
        count(&spans, "workflow ProbeWorkflow"),
        1,
        "replay must not duplicate spans"
    );
    let http = span_named(&spans, "POST /start");
    let workflow = span_named(&spans, "workflow ProbeWorkflow");
    let parents: HashSet<_> = spans
        .iter()
        .filter(|span| span.name == "activity probe_activity")
        .map(|span| span.parent_span_id)
        .collect();
    // The first activity is scheduled by the recorded execution, the second by a replay.
    assert_eq!(
        parents,
        HashSet::from([workflow.span_context.span_id(), http.span_context.span_id()])
    );
}
