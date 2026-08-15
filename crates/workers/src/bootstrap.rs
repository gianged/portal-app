use std::{sync::Arc, time::Instant};

use anyhow::Context;
use apalis_redis::RedisStorage;
use tokio::fs;

use application::{
    AuditProjector, EmailNotifier, FlexHoursService, LeaveBalanceService, MaintenanceService,
    NotificationFanout, PolicyProvider, RepairService, ReportArchivist, ReportAssembler,
    ReportService,
    events::EventBus,
    permissions::{AccessProvisioner, Permissions},
    resilience::{CircuitBreaker, Drainer, DrainerConfig, HealthRegistry, retry},
};
use domain::{
    health::BackendId,
    ports::{
        authz_client::AuthzClient, event_publisher::EventPublisher, file_storage::FileStorage,
        health::HealthCheck, job_queue::JobQueue, mailer::Mailer, report_renderer::ReportRenderer,
        spool::Spool, token_revocation::TokenRevocation,
    },
    repository::{
        AuditRepository, ChannelRepository, ChatAttachmentRepository, DayOffRepository,
        FlexHoursRepository, GroupRepository, HolidayRepository, LeaveBalanceRepository,
        MessageRepository, NotificationRepository, OutboxRepository, PolicyRepository,
        ProjectRepository, ReportArchiveRepository, ReportStatsRepository, RequestRepository,
        TicketRepository, UserRepository,
    },
};
use infrastructure::{
    health::{PgHealthCheck, RedisHealthCheck, ScyllaHealthCheck},
    jobs::{
        self, ApalisEmailQueue, ApalisNotificationQueue, EmailEnvelope, NotificationEnvelope,
        RepairEnvelope,
    },
    local_storage::LocalStorage,
    mailer::{LogMailer, SmtpMailer},
    openfga::{self, OpenFgaAuthzClient},
    postgres::{
        self, PgAuditRepo, PgChatAttachmentRepo, PgDayOffRepo, PgFlexRepo, PgGroupRepo,
        PgHolidayRepo, PgLeaveBalanceRepo, PgNotificationRepo, PgOutboxRepo, PgPolicyRepo,
        PgProjectRepo, PgReportingRepo, PgRequestRepo, PgTicketRepo, PgUserRepo,
    },
    redis::{RedisEventPublisher, RedisSpool, RedisTokenRevocation},
    report::PrintPdfReportRenderer,
    scylla::{self, ScyllaChatRepo},
    signed_url::SignedUrl,
};

use crate::config::Config;

/// Data-access ports, all backed by the one Postgres pool and the one Scylla session.
struct Repos {
    notifications: Arc<dyn NotificationRepository>,
    groups: Arc<dyn GroupRepository>,
    users: Arc<dyn UserRepository>,
    requests: Arc<dyn RequestRepository>,
    channels: Arc<dyn ChannelRepository>,
    messages: Arc<dyn MessageRepository>,
    tickets: Arc<dyn TicketRepository>,
    projects: Arc<dyn ProjectRepository>,
    chat_attachments: Arc<dyn ChatAttachmentRepository>,
    audit: Arc<dyn AuditRepository>,
    audit_outbox: Arc<dyn OutboxRepository>,
    holidays: Arc<dyn HolidayRepository>,
    leave_balances: Arc<dyn LeaveBalanceRepository>,
    day_offs: Arc<dyn DayOffRepository>,
    flex_hours: Arc<dyn FlexHoursRepository>,
    report_stats: Arc<dyn ReportStatsRepository>,
    report_archive: Arc<dyn ReportArchiveRepository>,
}

/// Everything that has to be dialled or opened before a service can be assembled.
struct Backends {
    repos: Repos,
    policy: Arc<PolicyProvider>,
    storage: RedisStorage<NotificationEnvelope>,
    email_storage: RedisStorage<EmailEnvelope>,
    repair_storage: RedisStorage<RepairEnvelope>,
    publisher: Arc<dyn EventPublisher>,
    authz: Arc<dyn AuthzClient>,
    revocation: Arc<dyn TokenRevocation>,
    mailer: Arc<dyn Mailer>,
    pg_health: Arc<dyn HealthCheck>,
    scylla_health: Arc<dyn HealthCheck>,
    redis_health: Arc<dyn HealthCheck>,
    chat_spool: Arc<dyn Spool>,
    job_spool: Arc<dyn Spool>,
    job_dead_letter: Arc<dyn Spool>,
}

/// Opens every backend under one shared `deadline`, so a binary started before
/// its infra waits instead of failing.
async fn connect(cfg: &Config, deadline: Instant) -> anyhow::Result<Backends> {
    let pool = retry::until_deadline("postgres", deadline, || {
        postgres::build_pool(&cfg.database_url, cfg.pg_max_connections)
    })
    .await
    .context("building postgres pool")?;
    let session = retry::until_deadline("scylla", deadline, || {
        scylla::build_session(&cfg.scylla_hosts, &cfg.scylla_keyspace)
    })
    .await
    .context("building scylla session")?;
    // One Scylla repo behind two narrow ports, so a service sees only the half it uses.
    let chat_repo = Arc::new(
        retry::until_deadline("scylla", deadline, || ScyllaChatRepo::new(session.clone()))
            .await
            .context("preparing scylla statements")?,
    );

    let storage = retry::until_deadline("redis (apalis jobs)", deadline, || {
        jobs::notification_storage(&cfg.redis_url)
    })
    .await
    .context("connecting apalis redis (jobs)")?;
    let email_storage = retry::until_deadline("redis (apalis email)", deadline, || {
        jobs::email_storage(&cfg.redis_url)
    })
    .await
    .context("connecting apalis redis (email jobs)")?;
    let repair_storage = retry::until_deadline("redis (apalis repair)", deadline, || {
        jobs::repair_storage(&cfg.redis_url)
    })
    .await
    .context("connecting apalis redis (repair jobs)")?;

    // system events (ticket auto-close): broadcast publisher, paired with a durable queue
    let publisher: Arc<dyn EventPublisher> = Arc::new(
        retry::until_deadline("redis (events)", deadline, || {
            RedisEventPublisher::new(&cfg.redis_url)
        })
        .await
        .context("connecting redis (events)")?,
    );

    // OpenFGA client: the repair handler writes tuples, so workers cannot boot without it.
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

    let policy_repo: Arc<dyn PolicyRepository> = Arc::new(PgPolicyRepo::new(pool.clone()));
    let policy = Arc::new(PolicyProvider::new(
        retry::until_deadline("postgres (policy)", deadline, || policy_repo.load())
            .await
            .context("loading attendance policy")?,
    ));

    // repair re-derives tuples/rows from DB; revocation mirrors server's session-version store
    let revocation: Arc<dyn TokenRevocation> = Arc::new(
        retry::until_deadline("redis (token revocation)", deadline, || {
            RedisTokenRevocation::new(&cfg.redis_url, cfg.session_ttl_secs * 2)
        })
        .await
        .context("connecting redis (token revocation)")?,
    );

    // SMTP when configured, log-only otherwise.
    let mailer: Arc<dyn Mailer> = match &cfg.email {
        Some(smtp) => Arc::new(
            SmtpMailer::new(
                &smtp.host,
                smtp.port,
                smtp.username.as_deref(),
                smtp.password.as_deref(),
                &smtp.from,
                smtp.tls,
            )
            .context("building smtp mailer")?,
        ),
        None => Arc::new(LogMailer),
    };

    let redis_health: Arc<dyn HealthCheck> = Arc::new(
        retry::until_deadline("redis (health)", deadline, || {
            RedisHealthCheck::new(&cfg.redis_url)
        })
        .await
        .context("connecting redis (health)")?,
    );

    // chat write-behind spool: batches the server parked while Scylla was down
    let chat_spool: Arc<dyn Spool> = Arc::new(
        retry::until_deadline("redis (chat spool)", deadline, || {
            RedisSpool::new(&cfg.redis_url, "chat")
        })
        .await
        .context("connecting redis (chat spool)")?,
    );
    // job-dispatch spool: server's last resort when gRPC and direct apalis both fail
    let job_spool: Arc<dyn Spool> = Arc::new(
        retry::until_deadline("redis (job spool)", deadline, || {
            RedisSpool::new(&cfg.redis_url, "jobs")
        })
        .await
        .context("connecting redis (job spool)")?,
    );
    // Terminus for spooled entries that can never replay; drained by hand.
    let job_dead_letter: Arc<dyn Spool> = Arc::new(
        retry::until_deadline("redis (job dead-letter spool)", deadline, || {
            RedisSpool::new(&cfg.redis_url, "jobs-dead")
        })
        .await
        .context("connecting redis (job dead-letter spool)")?,
    );

    // One Pg repo backs both the aggregate reads and the archive.
    let report_repo = Arc::new(PgReportingRepo::new(pool.clone()));
    let repos = Repos {
        notifications: Arc::new(PgNotificationRepo::new(pool.clone())),
        groups: Arc::new(PgGroupRepo::new(pool.clone())),
        users: Arc::new(PgUserRepo::new(pool.clone())),
        requests: Arc::new(PgRequestRepo::new(pool.clone())),
        channels: chat_repo.clone(),
        messages: chat_repo,
        tickets: Arc::new(PgTicketRepo::new(pool.clone())),
        projects: Arc::new(PgProjectRepo::new(pool.clone())),
        chat_attachments: Arc::new(PgChatAttachmentRepo::new(pool.clone())),
        audit: Arc::new(PgAuditRepo::new(pool.clone())),
        audit_outbox: Arc::new(PgOutboxRepo::new(pool.clone())),
        holidays: Arc::new(PgHolidayRepo::new(pool.clone())),
        leave_balances: Arc::new(PgLeaveBalanceRepo::new(pool.clone())),
        day_offs: Arc::new(PgDayOffRepo::new(pool.clone())),
        flex_hours: Arc::new(PgFlexRepo::new(pool.clone())),
        report_stats: report_repo.clone(),
        report_archive: report_repo,
    };

    Ok(Backends {
        repos,
        policy,
        storage,
        email_storage,
        repair_storage,
        publisher,
        authz,
        revocation,
        mailer,
        pg_health: Arc::new(PgHealthCheck::new(pool)),
        scylla_health: Arc::new(ScyllaHealthCheck::new(session)),
        redis_health,
        chat_spool,
        job_spool,
        job_dead_letter,
    })
}

/// The application services the job handlers and maintenance loops run on.
struct Services {
    fanout: Arc<NotificationFanout>,
    audit_projector: Arc<AuditProjector>,
    repair_service: Arc<RepairService>,
    maintenance: Arc<MaintenanceService>,
    report: Arc<ReportService>,
    leave: Arc<LeaveBalanceService>,
    flex: Arc<FlexHoursService>,
    email_queue: Arc<dyn JobQueue>,
}

/// Wires the services over the connected ports. Pure assembly: no IO here.
fn services(backends: &Backends, cfg: &Config) -> Services {
    let Repos {
        notifications,
        groups,
        users,
        requests,
        channels,
        tickets,
        projects,
        chat_attachments,
        audit,
        audit_outbox,
        holidays,
        leave_balances,
        day_offs,
        flex_hours,
        report_stats,
        report_archive,
        ..
    } = &backends.repos;

    let signer = Arc::new(SignedUrl::new(cfg.storage_signing_secret.as_bytes()));
    let file_storage: Arc<dyn FileStorage> = Arc::new(LocalStorage::new(
        cfg.storage_root.clone(),
        &cfg.storage_public_base,
        signer,
    ));
    let events = Arc::new(EventBus::new(
        backends.publisher.clone(),
        Arc::new(ApalisNotificationQueue::new(backends.storage.clone())),
    ));
    let access = Arc::new(AccessProvisioner::new(
        groups.clone(),
        backends.authz.clone(),
    ));
    let perms = Arc::new(Permissions::new(
        users.clone(),
        groups.clone(),
        backends.authz.clone(),
    ));

    let leave = Arc::new(LeaveBalanceService::new(
        leave_balances.clone(),
        holidays.clone(),
        day_offs.clone(),
        backends.policy.clone(),
        perms.clone(),
        events.clone(),
    ));
    // Permissions passed though the sweep uses no authz; constructor requires it
    let flex = Arc::new(FlexHoursService::new(
        flex_hours.clone(),
        backends.policy.clone(),
        perms.clone(),
        events.clone(),
    ));

    // Stateless renderer, so one instance serves every archived report.
    let report_renderer: Arc<dyn ReportRenderer> = Arc::new(PrintPdfReportRenderer::new());
    let report_assembler = Arc::new(ReportAssembler::new(
        report_stats.clone(),
        leave.clone(),
        flex.clone(),
    ));
    let report_archivist = Arc::new(ReportArchivist::new(
        report_archive.clone(),
        report_renderer,
        file_storage.clone(),
        users.clone(),
        report_assembler.clone(),
    ));
    let report = Arc::new(ReportService::new(
        report_assembler,
        report_archivist,
        users.clone(),
        perms.clone(),
    ));

    let maintenance = Arc::new(MaintenanceService::new(
        notifications.clone(),
        requests.clone(),
        tickets.clone(),
        chat_attachments.clone(),
        users.clone(),
        report_archive.clone(),
        file_storage,
        events,
    ));
    let audit_projector = Arc::new(AuditProjector::new(audit.clone(), audit_outbox.clone()));
    let repair_service = Arc::new(RepairService::new(
        users.clone(),
        groups.clone(),
        projects.clone(),
        tickets.clone(),
        day_offs.clone(),
        channels.clone(),
        access,
        leave.clone(),
        backends.revocation.clone(),
    ));

    let notifier = Arc::new(EmailNotifier::new(
        users.clone(),
        Arc::new(ApalisEmailQueue::new(backends.email_storage.clone())),
        &cfg.portal_base_url,
    ));
    // Dedicated queue handle for the report scheduler's email fan-out.
    let email_queue: Arc<dyn JobQueue> =
        Arc::new(ApalisEmailQueue::new(backends.email_storage.clone()));
    let fanout = Arc::new(
        NotificationFanout::new(
            notifications.clone(),
            groups.clone(),
            users.clone(),
            requests.clone(),
            channels.clone(),
            tickets.clone(),
            projects.clone(),
        )
        .with_email(notifier),
    );

    Services {
        fanout,
        audit_projector,
        repair_service,
        maintenance,
        report,
        leave,
        flex,
        email_queue,
    }
}

/// Health registry plus the per-backend probes for the datastores the job
/// handlers write to.
fn health(backends: &Backends) -> (Arc<HealthRegistry>, Vec<Arc<dyn HealthCheck>>) {
    let registry = Arc::new(HealthRegistry::new(&[
        BackendId::Postgres,
        BackendId::Scylla,
        BackendId::Redis,
    ]));
    let checks = vec![
        backends.pg_health.clone(),
        backends.scylla_health.clone(),
        backends.redis_health.clone(),
    ];
    (registry, checks)
}

/// Everything the job handlers need, assembled once at startup.
pub struct WorkerContext {
    pub fanout: Arc<NotificationFanout>,
    pub storage: RedisStorage<NotificationEnvelope>,
    /// Outbox-driven audit projector, drained by a supervised poll loop.
    pub audit_projector: Arc<AuditProjector>,
    /// Worker-side reconciles for post-commit obligations that failed inline.
    pub repair_service: Arc<RepairService>,
    pub repair_storage: RedisStorage<RepairEnvelope>,
    pub maintenance: Arc<MaintenanceService>,
    pub mailer: Arc<dyn Mailer>,
    pub email_storage: RedisStorage<EmailEnvelope>,
    pub report: Arc<ReportService>,
    /// Leave-balance service driving the scheduled expiry sweep.
    pub leave: Arc<LeaveBalanceService>,
    /// Flex-hours service driving the month-end reconciliation sweep.
    pub flex: Arc<FlexHoursService>,
    pub email_queue: Arc<dyn JobQueue>,
    /// Per-backend breakers + the prober that drives them.
    pub health_registry: Arc<HealthRegistry>,
    pub health_checks: Vec<Arc<dyn HealthCheck>>,
    /// Postgres breaker, shared into the PG-writing job handlers as a fail-fast gate.
    pub pg_breaker: Arc<CircuitBreaker>,
    /// Replays chat batches that couldn't reach Scylla during an outage.
    pub chat_drainer: Drainer,
    /// Job dispatches the server spooled while both enqueue hops were down.
    pub job_spool: Arc<dyn Spool>,
    /// Terminus for spooled dispatches that can never replay.
    pub job_dead_letter: Arc<dyn Spool>,
}

/// Builds the infrastructure adapters and opens the apalis job storage the worker
/// consumes. Mirrors the server composition root, minus the HTTP/authz slice.
pub async fn build(cfg: &Config) -> anyhow::Result<WorkerContext> {
    let deadline = Instant::now() + cfg.startup_timeout;
    let backends = connect(cfg, deadline).await?;
    let Services {
        fanout,
        audit_projector,
        repair_service,
        maintenance,
        report,
        leave,
        flex,
        email_queue,
    } = services(&backends, cfg);
    let (health_registry, health_checks) = health(&backends);

    let pg_breaker = health_registry
        .breaker(BackendId::Postgres)
        .expect("postgres breaker registered");
    let scylla_breaker = health_registry
        .breaker(BackendId::Scylla)
        .expect("scylla breaker registered");
    // chat write-behind drainer: replays server-spooled batches, paced by Scylla breaker
    let chat_drainer = Drainer::new(
        backends.chat_spool,
        backends.repos.messages,
        scylla_breaker,
        DrainerConfig::default(),
    );

    Ok(WorkerContext {
        fanout,
        storage: backends.storage,
        audit_projector,
        repair_service,
        repair_storage: backends.repair_storage,
        maintenance,
        mailer: backends.mailer,
        email_storage: backends.email_storage,
        report,
        leave,
        flex,
        email_queue,
        health_registry,
        health_checks,
        pg_breaker,
        chat_drainer,
        job_spool: backends.job_spool,
        job_dead_letter: backends.job_dead_letter,
    })
}
