//! The HTTP composition root: everything concrete is built here and injected as
//! a port everywhere else.
//!
//! [`build`] runs three stages against one shared startup deadline, so a binary
//! started before its infra waits instead of dying: connect the backends with
//! retry, assemble the application services into [`AppState`], then compose the
//! router and spawn the background tasks (health prober, chat-ingest drain,
//! internal gRPC plane).
//!
//! Job dispatch leaves through a breaker-gated chain rather than a single hop:
//! workers gRPC first, a direct apalis push second, the durable Redis spool
//! last, so an enqueue survives losing either transport.
//!
//! Middleware is declared inside-out but applies outside-in: trace, request id,
//! IP allowlist, then auth on the protected sub-router only. Public routes
//! (login, `/healthz`, `/readyz`) sit outside the auth layer by construction.

use std::{
    any::Any,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Context;
use axum::{
    Json, Router,
    error_handling::HandleErrorLayer,
    extract::{DefaultBodyLimit, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing,
};
use tokio::{
    fs,
    sync::{mpsc, oneshot},
    task::JoinHandle,
};
use tower::{
    BoxError, ServiceBuilder, limit::GlobalConcurrencyLimitLayer, load_shed::LoadShedLayer,
};
use tower_http::{
    catch_panic::CatchPanicLayer,
    compression::CompressionLayer,
    cors::{AllowOrigin, CorsLayer},
    set_header::SetResponseHeaderLayer,
    timeout::TimeoutLayer,
};

use application::{
    Repair, bootstrap,
    events::EventBus,
    permissions::{AccessProvisioner, Permissions},
    resilience::{self, CircuitBreaker, DispatchQueue, HealthRegistry, retry},
    service::{
        AnnouncementService, AuditService, ChatIngest, ChatIngestConfig, ChatService,
        CommentService, DailyReportService, DayOffService, ExtReadService, FlexHoursService,
        GroupService, HolidayService, LeaveBalanceService, NotificationService, OvertimeService,
        PolicyProvider, PolicyService, ProjectService, ReadPlaneService, ReportArchivist,
        ReportAssembler, ReportService, RequestService, ServiceAccountService, TicketService,
        UserService,
    },
};
use domain::{
    health::{BackendId, HealthStatus},
    model::{AttendancePolicy, Message},
    ports::{
        authz_client::AuthzClient, event_publisher::EventPublisher,
        event_subscriber::EventSubscriber, file_storage::FileStorage, health::HealthCheck,
        job_queue::JobQueue, presence::Presence, rate_limit::RateLimit,
        report_renderer::ReportRenderer, signed_url::SignedUrlVerifier, spool::Spool,
        token_revocation::TokenRevocation,
    },
    repository::{
        AnnouncementRepository, AuditRepository, ChannelRepository, ChatAttachmentRepository,
        CommentRepository, DailyReportRepository, DayOffRepository, FlexHoursRepository,
        GroupRepository, HolidayRepository, LeaveBalanceRepository, MessageRepository,
        NotificationRepository, OvertimeRepository, PolicyRepository, ProjectRepository,
        ReportArchiveRepository, ReportStatsRepository, RequestRepository,
        ServiceAccountRepository, TicketRepository, UserRepository,
    },
};
use infrastructure::{
    grpc_jobs::GrpcJobQueue,
    health::{
        OpenFgaHealthCheck, PgHealthCheck, RedisHealthCheck, ScyllaHealthCheck,
        WorkersGrpcHealthCheck,
    },
    jobs::{self, ApalisNotificationQueue, ApalisRepairQueue},
    local_storage::LocalStorage,
    openfga::{self, OpenFgaAuthzClient},
    postgres::{
        self, PgAuditRepo, PgChatAttachmentRepo, PgCommentRepo, PgDailyReportRepo, PgDayOffRepo,
        PgFlexRepo, PgGroupRepo, PgHolidayRepo, PgLeaveBalanceRepo, PgNotificationRepo,
        PgOvertimeRepo, PgPolicyRepo, PgProjectRepo, PgReportingRepo, PgRequestRepo,
        PgServiceAccountRepo, PgTicketRepo, PgUserRepo,
    },
    redis::{
        PresenceStore, RateLimiter, RedisEventPublisher, RedisEventSubscriber, RedisSpool,
        RedisTokenRevocation,
    },
    report::PrintPdfReportRenderer,
    scylla::{self, ScyllaChatRepo},
    signed_url::SignedUrl,
    telemetry,
};
use shared::dto::{
    common::{ApiError, ErrorCode},
    health::{BackendHealth, BackendStatus, ReadinessResponse},
};

use crate::{
    auth::TokenService,
    config::Config,
    grpc::{GrpcPlane, query::QueryService},
    middleware::{
        auth,
        ip_allowlist::{self, IpAllowlist},
        rate_limit::{self, RateLimits},
        request_id, service_account, trace,
    },
    realtime::Realtime,
    resolve,
    // `auth` = middleware module; `routes::auth` stays path-qualified at call sites
    routes::{
        self, announcements, audit, chat, chat_ws, daily_reports, day_off, ext, files, flex_hours,
        groups, holidays, leave_balance, notifications, overtime, policy, projects, reports,
        requests, service_accounts, tickets, users,
    },
};

/// Dependency-injection seam shared by every handler; cloning copies a stack of
/// `Arc`s plus the small config values. Every infrastructure-backed dependency
/// is a trait object, so the router can be exercised against in-memory fakes in
/// tests.
#[derive(Clone)]
pub struct AppState {
    pub user: Arc<UserService>,
    pub group: Arc<GroupService>,
    pub project: Arc<ProjectService>,
    pub request: Arc<RequestService>,
    pub ticket: Arc<TicketService>,
    pub chat: Arc<ChatService>,
    // write-behind buffer: WS SendMessage enqueues here instead of inline `chat.post_message`
    pub chat_ingest: Arc<ChatIngest>,
    pub comment: Arc<CommentService>,
    pub announcement: Arc<AnnouncementService>,
    pub notification: Arc<NotificationService>,
    pub report: Arc<ReportService>,
    // tunable attendance limits; other services read the same `PolicyProvider` it wraps
    pub policy: Arc<PolicyService>,
    // Daily reports: staff describe their day; leaders review per group.
    pub daily_report: Arc<DailyReportService>,
    // HR-maintained public-holiday calendar.
    pub holiday: Arc<HolidayService>,
    // Leave grants + ledger; consumed/refunded by day-off, swept for expiry.
    pub leave: Arc<LeaveBalanceService>,
    // Leave requests with leader/HR approval.
    pub day_off: Arc<DayOffService>,
    // Overtime requests with leader/HR approval, capped monthly by policy.
    pub overtime: Arc<OvertimeService>,
    // Per-day flexible-hours requests with leader approval, settled monthly.
    pub flex: Arc<FlexHoursService>,
    // Admin-managed API keys for the external read surface.
    pub service_accounts: Arc<ServiceAccountService>,
    // Scope-gated read-only queries backing /api/ext/v1.
    pub ext_read: Arc<ExtReadService>,
    // Director/HR gate for the report endpoints (resolved per request).
    pub perms: Arc<Permissions>,
    // session-cookie tokens for the auth middleware; `realtime` for the chat WebSocket
    pub token: Arc<TokenService>,
    // Server-side token revocation (logout denylist + per-user version), checked by auth middleware.
    pub revocation: Arc<dyn TokenRevocation>,
    pub realtime: Realtime,
    // Short-TTL user-summary cache for the WS fan-out path.
    pub summary_cache: Arc<resolve::SummaryCache>,
    pub audit: Arc<AuditService>,
    pub presence: Arc<dyn Presence>,
    pub rate_limiter: Arc<dyn RateLimit>,
    pub rate_limits: RateLimits,
    // network gate: allowlisted CIDRs + flag, checked by ip_allowlist before auth
    pub ip_allowlist: IpAllowlist,
    pub storage: Arc<dyn FileStorage>,
    // same signer as `FileStorage::presign_get`; verifies `?exp&sig` on `/files`
    pub signed_url: Arc<dyn SignedUrlVerifier>,
    // Per-backend circuit breakers + health snapshot, read by `/readyz`.
    pub health: Arc<HealthRegistry>,
}

/// Owns the chat ingest drain task so the serving loop can flush its buffered
/// tail before exit. [`Self::shutdown`] signals the loop and waits for it.
pub struct IngestShutdown {
    trigger: oneshot::Sender<()>,
    drain: JoinHandle<()>,
}

impl IngestShutdown {
    /// Signals the chat drain loop to flush its tail, then awaits it. Errors
    /// (loop already gone) are ignored: there is nothing left to drain.
    pub async fn shutdown(self) {
        let _ = self.trigger.send(());
        let _ = self.drain.await;
    }
}

/// Builds the credentialed CORS layer from the origins already validated by
/// `config::from_env` (a malformed origin fails startup there). Credentialed
/// CORS forbids a wildcard origin, so the allow-list is always explicit.
pub fn cors_layer(origins: &[HeaderValue]) -> CorsLayer {
    CorsLayer::new()
        .allow_origin(AllowOrigin::list(origins.iter().cloned()))
        .allow_credentials(true)
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PATCH,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers([header::CONTENT_TYPE])
}

/// Ceiling on concurrently-served requests; excess is shed with 503. WS
/// connections release their slot at upgrade, so this bounds request work, not
/// connected users.
const MAX_IN_FLIGHT: usize = 512;

/// Responder for the load-shed layer: the only error it can surface is
/// `Overloaded`, mapped to a structured 503.
async fn on_overload(_: BoxError) -> Response {
    let body = ApiError {
        code: ErrorCode::Internal,
        message: "server overloaded, retry shortly".to_owned(),
    };
    (StatusCode::SERVICE_UNAVAILABLE, Json(body)).into_response()
}

/// Process liveness: returns `200 ok` as long as the process is up. Deliberately
/// dependency-free so it never flaps on a backend outage.
async fn healthz() -> &'static str {
    "ok"
}

fn map_status(status: HealthStatus) -> BackendStatus {
    match status {
        HealthStatus::Up => BackendStatus::Up,
        HealthStatus::Degraded => BackendStatus::Degraded,
        HealthStatus::Down => BackendStatus::Down,
    }
}

/// Worst status across all backends: any gating `Down` -> `Down`, else
/// anything short of `Up` -> `Degraded`, else `Up`. Non-gating backends
/// (workers gRPC) surface as at most `Degraded`: job dispatch survives them
/// via the fallback hops, so they must not drain the instance.
fn overall_status(snapshot: &[(BackendId, HealthStatus)]) -> BackendStatus {
    if snapshot
        .iter()
        .any(|(id, s)| *s == HealthStatus::Down && id.gates_readiness())
    {
        BackendStatus::Down
    } else if snapshot.iter().any(|(_, s)| *s != HealthStatus::Up) {
        BackendStatus::Degraded
    } else {
        BackendStatus::Up
    }
}

/// Readiness: reports each backend's health from the circuit breakers and returns
/// `503` when any backend is `Down`, so a load balancer / orchestrator drains
/// this instance while it can't serve, and `200` while all are `Up`/`Degraded`.
async fn readyz(State(state): State<AppState>) -> Response {
    let snapshot = state.health.status();
    let backends: Vec<BackendHealth> = snapshot
        .iter()
        .map(|(id, status)| BackendHealth {
            backend: id.as_str().to_owned(),
            status: map_status(*status),
        })
        .collect();
    let overall = overall_status(&snapshot);
    let code = if overall == BackendStatus::Down {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::OK
    };
    (
        code,
        Json(ReadinessResponse {
            status: overall,
            backends,
        }),
    )
        .into_response()
}

/// Catch-panic responder: logs the panic payload and returns the same
/// `{ code, message }` 500 body the rest of the API emits, so a handler panic is
/// a structured error response rather than a dropped connection.
#[allow(clippy::needless_pass_by_value)]
fn on_panic(err: Box<dyn Any + Send + 'static>) -> Response {
    let message = err
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| err.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("<non-string panic payload>");
    tracing::error!(target: "panic", panic = message, "request handler panicked; returning 500");
    let body = ApiError {
        code: ErrorCode::Internal,
        message: "internal server error".to_owned(),
    };
    (StatusCode::INTERNAL_SERVER_ERROR, Json(body)).into_response()
}

/// Composes the route tree and middleware stack over a fully-built [`AppState`].
/// Split out from [`build`] so tests can drive the real router against in-memory
/// fakes without standing up infrastructure. CORS and connect-info are applied by
/// the caller ([`build`] / `main`), since they depend on config/runtime wiring
/// rather than the route tree.
pub fn router(state: AppState) -> Router {
    // `route_layer` so unmatched paths 404 not 401; auth outer inserts `AuthUser` for the limiter
    let protected = routes::auth::me_router()
        .merge(users::router())
        .merge(groups::router())
        .merge(projects::router())
        .merge(requests::router())
        .merge(tickets::router())
        .merge(chat::router())
        .merge(chat_ws::router())
        .merge(announcements::router())
        .merge(notifications::router())
        .merge(audit::router())
        .merge(reports::router())
        .merge(policy::router())
        .merge(daily_reports::router())
        .merge(holidays::router())
        .merge(leave_balance::router())
        .merge(day_off::router())
        .merge(overtime::router())
        .merge(flex_hours::router())
        .merge(service_accounts::router())
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            rate_limit::per_user,
        ))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));

    // Public API: login / logout carry no session yet; rate-limited per client IP.
    let public = routes::auth::public_router().route_layer(middleware::from_fn_with_state(
        state.clone(),
        rate_limit::per_ip,
    ));

    // signed `?exp&sig` already scopes each fetch; no per-user limiter for image-heavy pages
    let files = files::router().route_layer(middleware::from_fn_with_state(
        state.clone(),
        auth::require_auth,
    ));
    // API tree only: /healthz must answer under overload, /readyz reads breakers not backends
    let api = public
        .merge(protected)
        .merge(files)
        // backstop over the per-call bounds; 30s leaves room for 25 MiB uploads on slow links
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(30),
        ))
        // one stack: load-shed error handled before axum sees it, so 503 at capacity not queueing
        .layer(
            ServiceBuilder::new()
                .layer(HandleErrorLayer::new(on_overload))
                .layer(LoadShedLayer::new())
                .layer(GlobalConcurrencyLimitLayer::new(MAX_IN_FLIGHT)),
        );

    // out of the SPA tree's load-shed: script bursts bounded by the per-key limiter instead
    let ext_api = ext::router()
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            service_account::require_service_account,
        ))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            Duration::from_secs(30),
        ));

    Router::new()
        .route("/healthz", routing::get(healthz))
        .route("/readyz", routing::get(readyz))
        .nest("/api/v1", api)
        .nest("/api/ext/v1", ext_api)
        // outermost-to-innermost; catch-panic innermost wraps handlers: panic -> logged 500
        .layer(CatchPanicLayer::custom(on_panic))
        .layer(CompressionLayer::new())
        // Global 1 MiB JSON cap; upload routes override with their own DefaultBodyLimit.
        .layer(DefaultBodyLimit::max(1024 * 1024))
        // no HSTS: internal plain HTTP; `if_not_present` lets a route override
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("DENY"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ))
        .layer(SetResponseHeaderLayer::if_not_present(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"),
        ))
        // inside trace + request-id so a rejected peer still gets a traced, correlated 403
        .layer(middleware::from_fn_with_state(
            state.clone(),
            ip_allowlist::enforce,
        ))
        .layer(middleware::from_fn(request_id::propagate))
        .layer(trace::layer())
        .with_state(state)
}

/// Every infrastructure adapter the services run on, dialled once by
/// [`connect_backends`] and kept as a port trait object wherever its consumers
/// only need the port. The authz composites sit here too: the company seed needs
/// `access` before any service exists.
struct Backends {
    // Postgres
    users: Arc<dyn UserRepository>,
    groups: Arc<dyn GroupRepository>,
    projects: Arc<dyn ProjectRepository>,
    requests: Arc<dyn RequestRepository>,
    tickets: Arc<dyn TicketRepository>,
    notifications: Arc<dyn NotificationRepository>,
    audit: Arc<dyn AuditRepository>,
    comments: Arc<dyn CommentRepository>,
    chat_attachments: Arc<dyn ChatAttachmentRepository>,
    daily_reports: Arc<dyn DailyReportRepository>,
    holidays: Arc<dyn HolidayRepository>,
    leave: Arc<dyn LeaveBalanceRepository>,
    day_off: Arc<dyn DayOffRepository>,
    overtime: Arc<dyn OvertimeRepository>,
    flex: Arc<dyn FlexHoursRepository>,
    service_accounts: Arc<dyn ServiceAccountRepository>,
    report_stats: Arc<dyn ReportStatsRepository>,
    report_archive: Arc<dyn ReportArchiveRepository>,
    policy_repo: Arc<dyn PolicyRepository>,
    // snapshot not a handle: read once at boot, so attendance checks stay lock-free
    policy: AttendancePolicy,
    // Scylla
    channels: Arc<dyn ChannelRepository>,
    messages: Arc<dyn MessageRepository>,
    announcements: Arc<dyn AnnouncementRepository>,
    // Redis
    publisher: Arc<dyn EventPublisher>,
    subscriber: Arc<dyn EventSubscriber>,
    presence: Arc<dyn Presence>,
    rate_limiter: Arc<dyn RateLimit>,
    revocation: Arc<dyn TokenRevocation>,
    chat_spool: Arc<dyn Spool>,
    notification_dispatch: Arc<dyn JobQueue>,
    repair_dispatch: Arc<dyn JobQueue>,
    // OpenFGA
    access: Arc<AccessProvisioner>,
    perms: Arc<Permissions>,
    // local filesystem
    storage: Arc<dyn FileStorage>,
    signed_url: Arc<dyn SignedUrlVerifier>,
    report_renderer: Arc<dyn ReportRenderer>,
    // breakers behind `/readyz` + the probes driving them
    health: Arc<HealthRegistry>,
    health_checks: Vec<Arc<dyn HealthCheck>>,
}

/// What [`assemble_services`] hands back: the [`AppState`] plus the two halves it
/// cannot hold - the ingest receiver its drain task consumes, and the read plane
/// the internal gRPC query service shares with `ext_read`.
struct Services {
    state: AppState,
    read_plane: Arc<ReadPlaneService>,
    chat_ingest_rx: mpsc::Receiver<Message>,
}

/// Job dispatch chain: workers gRPC first, a direct apalis push second, the
/// durable Redis spool last (replayed by the workers' drainer), so an enqueue
/// survives losing either transport. Returns the notification and repair queues;
/// both gate their primary hop on `workers_grpc_breaker`, the same breaker
/// `/readyz` reports.
async fn dispatch_chain(
    cfg: &Config,
    deadline: Instant,
    workers_grpc_breaker: Arc<CircuitBreaker>,
) -> anyhow::Result<(Arc<dyn JobQueue>, Arc<dyn JobQueue>)> {
    let jobs = ApalisNotificationQueue::new(
        retry::until_deadline("redis (apalis jobs)", deadline, || {
            jobs::notification_storage(&cfg.redis_url)
        })
        .await
        .context("connecting apalis redis (jobs)")?,
    );
    let repair_jobs = ApalisRepairQueue::new(
        retry::until_deadline("redis (apalis repair)", deadline, || {
            jobs::repair_storage(&cfg.redis_url)
        })
        .await
        .context("connecting apalis redis (repair jobs)")?,
    );
    let job_spool: Arc<dyn Spool> = Arc::new(
        retry::until_deadline("redis (job spool)", deadline, || {
            RedisSpool::new(&cfg.redis_url, "jobs")
        })
        .await
        .context("connecting redis (job spool)")?,
    );
    let grpc_dispatch: Arc<dyn JobQueue> = Arc::new(
        GrpcJobQueue::new(&cfg.workers_grpc_url, &cfg.internal_grpc_token)
            .context("building grpc job queue")?,
    );
    let notification: Arc<dyn JobQueue> = Arc::new(DispatchQueue::new(
        grpc_dispatch.clone(),
        Arc::new(jobs),
        job_spool.clone(),
        workers_grpc_breaker.clone(),
        telemetry::current_traceparent,
    ));
    let repair: Arc<dyn JobQueue> = Arc::new(DispatchQueue::new(
        grpc_dispatch,
        Arc::new(repair_jobs),
        job_spool,
        workers_grpc_breaker,
        telemetry::current_traceparent,
    ));
    Ok((notification, repair))
}

/// Probes feeding the per-backend breakers. Postgres and Scylla reuse the handles
/// already dialled; the rest open their own connection.
async fn health_probes(
    cfg: &Config,
    deadline: Instant,
    pg: Arc<dyn HealthCheck>,
    scylla: Arc<dyn HealthCheck>,
) -> anyhow::Result<Vec<Arc<dyn HealthCheck>>> {
    Ok(vec![
        pg,
        scylla,
        Arc::new(
            retry::until_deadline("redis (health)", deadline, || {
                RedisHealthCheck::new(&cfg.redis_url)
            })
            .await
            .context("connecting redis (health)")?,
        ),
        Arc::new(
            OpenFgaHealthCheck::new(&cfg.openfga_api_url, cfg.openfga_bearer_token.clone())
                .context("building openfga health check")?,
        ),
        Arc::new(
            WorkersGrpcHealthCheck::new(&cfg.workers_grpc_url)
                .context("building workers grpc health check")?,
        ),
    ])
}

/// Dials every backend under one shared `deadline`, so a binary started before
/// its infrastructure waits instead of dying, and hands the adapters back as
/// ports. `OpenFGA` is initialised here (get-or-create store + model), so no
/// external bootstrap step is required.
///
/// # Panics
/// Panics only if the workers-gRPC breaker is missing from the health registry,
/// which cannot happen: the registry is built from `BackendId::ALL` just above.
async fn connect_backends(cfg: &Config, deadline: Instant) -> anyhow::Result<Backends> {
    let pool = retry::until_deadline("postgres", deadline, || {
        postgres::build_pool(&cfg.database_url, cfg.pg_max_connections)
    })
    .await
    .context("building postgres pool")?;
    let users: Arc<dyn UserRepository> = Arc::new(PgUserRepo::new(pool.clone()));
    let groups: Arc<dyn GroupRepository> = Arc::new(PgGroupRepo::new(pool.clone()));
    let projects: Arc<dyn ProjectRepository> = Arc::new(PgProjectRepo::new(pool.clone()));
    let requests: Arc<dyn RequestRepository> = Arc::new(PgRequestRepo::new(pool.clone()));
    let tickets: Arc<dyn TicketRepository> = Arc::new(PgTicketRepo::new(pool.clone()));
    let notifications: Arc<dyn NotificationRepository> =
        Arc::new(PgNotificationRepo::new(pool.clone()));
    let audit: Arc<dyn AuditRepository> = Arc::new(PgAuditRepo::new(pool.clone()));
    let comments: Arc<dyn CommentRepository> = Arc::new(PgCommentRepo::new(pool.clone()));
    let chat_attachments: Arc<dyn ChatAttachmentRepository> =
        Arc::new(PgChatAttachmentRepo::new(pool.clone()));
    let daily_reports: Arc<dyn DailyReportRepository> =
        Arc::new(PgDailyReportRepo::new(pool.clone()));
    let holidays: Arc<dyn HolidayRepository> = Arc::new(PgHolidayRepo::new(pool.clone()));
    let leave: Arc<dyn LeaveBalanceRepository> = Arc::new(PgLeaveBalanceRepo::new(pool.clone()));
    let day_off: Arc<dyn DayOffRepository> = Arc::new(PgDayOffRepo::new(pool.clone()));
    let overtime: Arc<dyn OvertimeRepository> = Arc::new(PgOvertimeRepo::new(pool.clone()));
    let flex: Arc<dyn FlexHoursRepository> = Arc::new(PgFlexRepo::new(pool.clone()));
    let service_accounts: Arc<dyn ServiceAccountRepository> =
        Arc::new(PgServiceAccountRepo::new(pool.clone()));
    // one Pg repo serves both the aggregate reads and the archive writes
    let report_repo = Arc::new(PgReportingRepo::new(pool.clone()));
    let report_stats: Arc<dyn ReportStatsRepository> = report_repo.clone();
    let report_archive: Arc<dyn ReportArchiveRepository> = report_repo;
    let policy_repo: Arc<dyn PolicyRepository> = Arc::new(PgPolicyRepo::new(pool.clone()));
    let policy = retry::until_deadline("postgres (policy)", deadline, || policy_repo.load())
        .await
        .context("loading attendance policy")?;

    let session = retry::until_deadline("scylla", deadline, || {
        scylla::build_session(&cfg.scylla_hosts, &cfg.scylla_keyspace)
    })
    .await
    .context("building scylla session")?;
    // Clone the session for the health probe before the repo takes ownership.
    let scylla_health: Arc<dyn HealthCheck> = Arc::new(ScyllaHealthCheck::new(session.clone()));
    // One Scylla repo behind three narrow ports, so a service sees only the half it uses.
    let chat_repo = Arc::new(
        retry::until_deadline("scylla", deadline, || ScyllaChatRepo::new(session.clone()))
            .await
            .context("preparing scylla statements")?,
    );
    let channels: Arc<dyn ChannelRepository> = chat_repo.clone();
    let messages: Arc<dyn MessageRepository> = chat_repo.clone();
    let announcements: Arc<dyn AnnouncementRepository> = chat_repo;

    let publisher: Arc<dyn EventPublisher> = Arc::new(
        retry::until_deadline("redis (events)", deadline, || {
            RedisEventPublisher::new(&cfg.redis_url)
        })
        .await
        .context("connecting redis (events)")?,
    );
    let subscriber: Arc<dyn EventSubscriber> = Arc::new(
        RedisEventSubscriber::new(&cfg.redis_url).context("building redis event subscriber")?,
    );
    let presence: Arc<dyn Presence> = Arc::new(
        retry::until_deadline("redis (presence)", deadline, || {
            PresenceStore::new(&cfg.redis_url)
        })
        .await
        .context("connecting redis (presence)")?,
    );
    let rate_limiter: Arc<dyn RateLimit> = Arc::new(
        retry::until_deadline("redis (rate limit)", deadline, || {
            RateLimiter::new(&cfg.redis_url)
        })
        .await
        .context("connecting redis (rate limit)")?
        .with_window(cfg.rate_limit_window_secs),
    );
    // 2x session TTL + refresh on touch: version keys can't lapse under a live token
    let revocation: Arc<dyn TokenRevocation> = Arc::new(
        retry::until_deadline("redis (token revocation)", deadline, || {
            RedisTokenRevocation::new(&cfg.redis_url, cfg.session_ttl_secs * 2)
        })
        .await
        .context("connecting redis (token revocation)")?,
    );
    // batch that can't reach Scylla spills here, not dropped after the optimistic ack
    let chat_spool: Arc<dyn Spool> = Arc::new(
        retry::until_deadline("redis (chat spool)", deadline, || {
            RedisSpool::new(&cfg.redis_url, "chat")
        })
        .await
        .context("connecting redis (chat spool)")?,
    );

    // dedicated key, never the JWT secret: tokens and links can't forge each other
    let signer = Arc::new(SignedUrl::new(cfg.storage_signing_secret.as_bytes()));
    let signed_url: Arc<dyn SignedUrlVerifier> = signer.clone();
    let storage: Arc<dyn FileStorage> = Arc::new(LocalStorage::new(
        cfg.storage_root.clone(),
        &cfg.storage_public_base,
        signer,
    ));
    let report_renderer: Arc<dyn ReportRenderer> = Arc::new(PrintPdfReportRenderer::new());

    // OpenFGA: resolve store + authorization model at startup.
    let model_json = fs::read_to_string(&cfg.openfga_model_path)
        .await
        .with_context(|| {
            format!(
                "reading openfga model from {}",
                cfg.openfga_model_path.display()
            )
        })?;
    let fga_config = retry::until_deadline("openfga", deadline, || {
        openfga::resolve_config(
            &cfg.openfga_api_url,
            "portal",
            &model_json,
            cfg.openfga_bearer_token.clone(),
        )
    })
    .await
    .context("resolving openfga store/model")?;
    let authz: Arc<dyn AuthzClient> =
        Arc::new(OpenFgaAuthzClient::new(fga_config).context("building openfga client")?);
    // `Permissions` resolves roles from users/groups, hence the repos beside the authz client
    let access = Arc::new(AccessProvisioner::new(groups.clone(), authz.clone()));
    let perms = Arc::new(Permissions::new(users.clone(), groups.clone(), authz));

    // before the dispatch chain: its primary hop shares the workers-gRPC breaker with `/readyz`
    let health = Arc::new(HealthRegistry::new(&BackendId::ALL));
    let workers_grpc_breaker = health
        .breaker(BackendId::WorkersGrpc)
        .expect("workers grpc breaker registered");
    let (notification_dispatch, repair_dispatch) =
        dispatch_chain(cfg, deadline, workers_grpc_breaker).await?;
    let health_checks = health_probes(
        cfg,
        deadline,
        Arc::new(PgHealthCheck::new(pool)),
        scylla_health,
    )
    .await?;

    Ok(Backends {
        users,
        groups,
        projects,
        requests,
        tickets,
        notifications,
        audit,
        comments,
        chat_attachments,
        daily_reports,
        holidays,
        leave,
        day_off,
        overtime,
        flex,
        service_accounts,
        report_stats,
        report_archive,
        policy_repo,
        policy,
        channels,
        messages,
        announcements,
        publisher,
        subscriber,
        presence,
        rate_limiter,
        revocation,
        chat_spool,
        notification_dispatch,
        repair_dispatch,
        access,
        perms,
        storage,
        signed_url,
        report_renderer,
        health,
        health_checks,
    })
}

/// Reporting stack behind the single [`ReportService`] the HTTP routes and the
/// internal query plane share: the assembler computes live figures, the archivist
/// renders and stores them.
fn reporting_stack(
    backends: &Backends,
    leave: Arc<LeaveBalanceService>,
    flex: Arc<FlexHoursService>,
) -> Arc<ReportService> {
    let assembler = Arc::new(ReportAssembler::new(
        backends.report_stats.clone(),
        leave,
        flex,
    ));
    let archivist = Arc::new(ReportArchivist::new(
        backends.report_archive.clone(),
        backends.report_renderer.clone(),
        backends.storage.clone(),
        backends.users.clone(),
        assembler.clone(),
    ));
    Arc::new(ReportService::new(
        assembler,
        archivist,
        backends.users.clone(),
        backends.perms.clone(),
    ))
}

/// Wires the application services over the connected [`Backends`] into the
/// [`AppState`] every handler shares. Nothing here dials, blocks, or fails, which
/// is what lets the integration tests assemble the same graph over in-memory
/// fakes.
fn assemble_services(backends: &Backends, cfg: &Config) -> Services {
    let perms = backends.perms.clone();
    let access = backends.access.clone();
    let events = Arc::new(EventBus::new(
        backends.publisher.clone(),
        backends.notification_dispatch.clone(),
    ));
    // Post-commit obligations that fail inline queue their reconcile here.
    let repair = Arc::new(Repair::new(backends.repair_dispatch.clone()));
    let audit_service = Arc::new(AuditService::new(backends.audit.clone(), perms.clone()));
    let token = Arc::new(TokenService::new(
        &cfg.jwt_secret,
        cfg.session_ttl_secs,
        cfg.cookie_secure,
    ));
    let realtime = Realtime::new(backends.publisher.clone(), backends.subscriber.clone());
    let policy_provider = Arc::new(PolicyProvider::new(backends.policy.clone()));

    let chat = Arc::new(ChatService::new(
        backends.channels.clone(),
        backends.messages.clone(),
        backends.users.clone(),
        backends.chat_attachments.clone(),
        backends.storage.clone(),
        perms.clone(),
        events.clone(),
    ));
    let (chat_ingest, chat_ingest_rx) = ChatIngest::new(
        chat.clone(),
        backends.messages.clone(),
        events.clone(),
        Some(backends.chat_spool.clone()),
        ChatIngestConfig::default(),
    );

    // hoisted: daily reports bump request progress from RequestWork completion hints
    let request_service = Arc::new(RequestService::new(
        backends.requests.clone(),
        backends.projects.clone(),
        backends.groups.clone(),
        backends.storage.clone(),
        perms.clone(),
        events.clone(),
    ));

    // no cycle: LeaveBalance takes the DayOff repo trait, DayOff takes the LeaveBalance service
    let holiday_service = Arc::new(HolidayService::new(
        backends.holidays.clone(),
        perms.clone(),
    ));
    let leave_service = Arc::new(LeaveBalanceService::new(
        backends.leave.clone(),
        backends.holidays.clone(),
        backends.day_off.clone(),
        policy_provider.clone(),
        perms.clone(),
        events.clone(),
    ));
    let day_off_service = Arc::new(DayOffService::new(
        backends.day_off.clone(),
        backends.holidays.clone(),
        leave_service.clone(),
        perms.clone(),
        events.clone(),
        repair.clone(),
    ));
    // Overtime: leader + HR approval, capped monthly by the cached policy.
    let overtime_service = Arc::new(OvertimeService::new(
        backends.overtime.clone(),
        policy_provider.clone(),
        perms.clone(),
        events.clone(),
    ));
    // Flexible hours: leader approval, per-day shape + monthly cap from policy.
    let flex_service = Arc::new(FlexHoursService::new(
        backends.flex.clone(),
        policy_provider.clone(),
        perms.clone(),
        events.clone(),
    ));

    let report_service = reporting_stack(backends, leave_service.clone(), flex_service.clone());
    let read_plane = Arc::new(ReadPlaneService::new(
        backends.projects.clone(),
        backends.requests.clone(),
        report_service.clone(),
    ));

    let state = AppState {
        user: Arc::new(UserService::new(
            backends.users.clone(),
            backends.groups.clone(),
            backends.requests.clone(),
            backends.channels.clone(),
            perms.clone(),
            access.clone(),
            events.clone(),
            repair.clone(),
            backends.revocation.clone(),
        )),
        group: Arc::new(GroupService::new(
            backends.groups.clone(),
            backends.projects.clone(),
            backends.channels.clone(),
            perms.clone(),
            access.clone(),
            events.clone(),
            repair.clone(),
        )),
        project: Arc::new(ProjectService::new(
            backends.projects.clone(),
            backends.requests.clone(),
            perms.clone(),
            access.clone(),
            events.clone(),
            repair.clone(),
        )),
        request: request_service.clone(),
        ticket: Arc::new(TicketService::new(
            backends.tickets.clone(),
            perms.clone(),
            access.clone(),
            events.clone(),
            repair.clone(),
        )),
        chat,
        chat_ingest,
        comment: Arc::new(CommentService::new(
            backends.comments.clone(),
            backends.requests.clone(),
            backends.tickets.clone(),
            perms.clone(),
            events.clone(),
        )),
        announcement: Arc::new(AnnouncementService::new(
            backends.channels.clone(),
            backends.messages.clone(),
            backends.announcements.clone(),
            perms.clone(),
            events.clone(),
        )),
        notification: Arc::new(NotificationService::new(
            backends.notifications.clone(),
            perms.clone(),
        )),
        report: report_service,
        service_accounts: Arc::new(ServiceAccountService::new(
            backends.service_accounts.clone(),
            perms.clone(),
            access.clone(),
        )),
        ext_read: Arc::new(ExtReadService::new(read_plane.clone(), perms.clone())),
        policy: Arc::new(PolicyService::new(
            backends.policy_repo.clone(),
            policy_provider.clone(),
            perms.clone(),
            events.clone(),
        )),
        daily_report: Arc::new(DailyReportService::new(
            backends.daily_reports.clone(),
            backends.groups.clone(),
            request_service,
            perms.clone(),
            events.clone(),
        )),
        holiday: holiday_service,
        leave: leave_service,
        day_off: day_off_service,
        overtime: overtime_service,
        flex: flex_service,
        perms,
        token,
        revocation: backends.revocation.clone(),
        realtime,
        summary_cache: Arc::new(resolve::SummaryCache::new(Duration::from_secs(30))),
        audit: audit_service,
        presence: backends.presence.clone(),
        rate_limiter: backends.rate_limiter.clone(),
        rate_limits: RateLimits {
            auth: cfg.auth_rate_limit,
            auth_ip: cfg.auth_ip_rate_limit,
            api: cfg.api_rate_limit,
            chat: cfg.chat_rate_limit,
            ext: cfg.ext_rate_limit,
            ext_ip: cfg.ext_ip_rate_limit,
        },
        ip_allowlist: IpAllowlist {
            enabled: cfg.ip_allowlist_enabled,
            nets: cfg.ip_allowlist.iter().copied().collect(),
            trusted_proxies: cfg.trusted_proxies.iter().copied().collect(),
        },
        storage: backends.storage.clone(),
        signed_url: backends.signed_url.clone(),
        health: backends.health.clone(),
    };

    Services {
        state,
        read_plane,
        chat_ingest_rx,
    }
}

/// Seeds the org singletons, then starts the two background tasks the serving
/// loop needs: the health prober that drives the breakers behind `/readyz`, and
/// the chat-ingest drain. Runs after [`assemble_services`], since the drain calls
/// straight into the services.
async fn seed_and_spawn(
    backends: &Backends,
    cfg: &Config,
    deadline: Instant,
    chat_ingest: Arc<ChatIngest>,
    chat_ingest_rx: mpsc::Receiver<Message>,
) -> anyhow::Result<IngestShutdown> {
    // Idempotent org bootstrap: company singleton tuples + general channel.
    retry::until_deadline("company seed", deadline, || {
        bootstrap::seed_company(backends.channels.as_ref(), backends.access.as_ref())
    })
    .await
    .context("seeding company singleton")?;

    // supervised so a panic restarts it
    let registry = backends.health.clone();
    let checks = backends.health_checks.clone();
    let interval = cfg.health_probe_interval;
    resilience::supervise("health-prober", move || {
        registry.clone().run_prober(checks.clone(), interval)
    });

    // single-use receiver + shutdown handshake: own spawn rather than the restart supervisor
    let (trigger, shutdown_rx) = oneshot::channel();
    let drain = tokio::spawn(chat_ingest.run(chat_ingest_rx, shutdown_rx));
    Ok(IngestShutdown { trigger, drain })
}

/// Builds every infrastructure adapter, assembles the application services, and
/// returns the HTTP router, an [`IngestShutdown`] handle for the chat drain
/// task, and the internal [`GrpcPlane`] for `run` to serve.
///
/// # Panics
/// Panics only if the workers-gRPC breaker is missing from the health registry,
/// which cannot happen: the registry is built from `BackendId::ALL`.
pub async fn build(cfg: &Config) -> anyhow::Result<(Router, IngestShutdown, GrpcPlane)> {
    // shared deadline: binary started before its infra retries instead of failing
    let deadline = Instant::now() + cfg.startup_timeout;
    let backends = connect_backends(cfg, deadline).await?;
    let Services {
        state,
        read_plane,
        chat_ingest_rx,
    } = assemble_services(&backends, cfg);
    let ingest_shutdown = seed_and_spawn(
        &backends,
        cfg,
        deadline,
        state.chat_ingest.clone(),
        chat_ingest_rx,
    )
    .await?;

    let grpc = GrpcPlane::new(
        cfg.grpc_addr,
        cfg.internal_grpc_token.clone(),
        QueryService::new(read_plane),
    );
    let app = router(state).layer(cors_layer(&cfg.cors_allowed_origins));
    Ok((app, ingest_shutdown, grpc))
}
