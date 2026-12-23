use std::{
    env,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::{IntoResponse, Response},
    routing::get,
};
use serde::Deserialize;
use serde::Serialize;
use sha2::{Digest, Sha256};
use sqlx::{PgPool, postgres::PgPoolOptions, types::Json as SqlJson};
use tracing_subscriber::EnvFilter;
use url::Url;
use uuid::Uuid;

#[derive(Clone)]
struct AppState {
    pool: PgPool,
}

#[derive(Serialize)]
struct PolicyResponse {
    environment_id: Uuid,
    version: i64,
    policy: serde_json::Value,
}

#[derive(Serialize)]
struct ErrorResponse {
    error: &'static str,
}

#[derive(Deserialize)]
struct PolicyDocument {
    allowed_schemes: Vec<String>,
    allowed_networks: Vec<String>,
    allowed_assets: Vec<String>,
    allowed_recipients: Vec<String>,
    max_per_payment_atomic: u128,
    max_hourly_atomic: u128,
    max_daily_atomic: u128,
    max_endpoint_attempts: u32,
    require_approval_for_first_recipient: bool,
    require_approval_for_price_spike: bool,
}

#[derive(Deserialize, Serialize)]
struct ReserveRequest {
    idempotency_key: String,
    agent_id: String,
    task_id: Option<String>,
    customer_id: Option<String>,
    resource_url: String,
    scheme: String,
    network: String,
    asset: String,
    pay_to: String,
    amount_atomic: String,
}

#[derive(Serialize)]
struct ReserveResponse {
    decision: &'static str,
    reason: &'static str,
    reservation_id: Option<Uuid>,
    approval_id: Option<Uuid>,
}

#[derive(Deserialize)]
struct PaymentListQuery {
    status: Option<String>,
    search: Option<String>,
    limit: Option<i64>,
}

#[derive(Serialize)]
struct GatewayPayment {
    id: Uuid,
    created_at: i64,
    finalized_at: Option<i64>,
    agent_id: String,
    task_id: Option<String>,
    customer_id: Option<String>,
    resource_url: String,
    pay_to: String,
    network: String,
    asset: String,
    amount_atomic: String,
    amount_usd: f64,
    status: String,
    reason: Option<String>,
    tx_hash: Option<String>,
}

#[derive(Serialize)]
struct GatewaySummary {
    total_entries: i64,
    settled_spend_24h: f64,
    pending_amount: f64,
    blocked_24h: i64,
}

#[derive(Serialize)]
struct GatewayApproval {
    id: Uuid,
    reason: String,
    expires_at: i64,
    agent_id: String,
    task_id: Option<String>,
    customer_id: Option<String>,
    resource_origin: String,
    network: String,
    asset: String,
    pay_to: String,
    amount_atomic: String,
}

#[derive(Deserialize)]
struct ApprovalDecisionRequest {
    operator_email: String,
    decision: String,
    note: Option<String>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let database_url = env::var("DATABASE_URL")?;
    let bind: SocketAddr = env::var("CONTROL_PLANE_BIND")
        .unwrap_or_else(|_| "127.0.0.1:4025".to_owned())
        .parse()?;
    let pool = PgPoolOptions::new()
        .max_connections(10)
        .acquire_timeout(Duration::from_secs(3))
        .connect(&database_url)
        .await?;

    let app = Router::new()
        .route("/healthz", get(live))
        .route("/readyz", get(ready))
        .route("/api/v1/gateway/policy", get(get_gateway_policy))
        .route("/api/v1/gateway/payments", get(list_gateway_payments))
        .route("/api/v1/gateway/summary", get(gateway_summary))
        .route("/api/v1/gateway/approvals", get(list_gateway_approvals))
        .route(
            "/api/v1/gateway/approvals/{id}/decision",
            axum::routing::post(decide_gateway_approval),
        )
        .route(
            "/api/v1/gateway/reservations",
            axum::routing::post(reserve_payment),
        )
        .route(
            "/api/v1/gateway/reservations/{id}/signing",
            axum::routing::post(claim_signing),
        )
        .route(
            "/api/v1/gateway/reservations/{id}/outcome",
            axum::routing::post(record_outcome),
        )
        .with_state(AppState { pool });

    let listener = tokio::net::TcpListener::bind(bind).await?;
    tracing::info!(%bind, "x402-guard control plane listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn reserve_payment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(request): Json<ReserveRequest>,
) -> Response {
    if request.idempotency_key.trim().is_empty()
        || request.idempotency_key.len() > 200
        || request.agent_id.trim().is_empty()
        || request.agent_id.len() > 200
        || request
            .task_id
            .as_ref()
            .is_some_and(|value| value.len() > 200)
        || request
            .customer_id
            .as_ref()
            .is_some_and(|value| value.len() > 200)
        || request.resource_url.len() > 2048
        || request.scheme.len() > 40
        || request.network.len() > 100
        || request.asset.len() > 128
        || request.pay_to.len() > 128
    {
        return reserve_error(StatusCode::BAD_REQUEST, "invalid_request");
    }
    if !is_canonical_amount(&request.amount_atomic) {
        return reserve_error(StatusCode::BAD_REQUEST, "invalid_amount");
    }
    let amount_atomic = match request.amount_atomic.parse::<u128>() {
        Ok(value) if value > 0 => value,
        _ => return reserve_error(StatusCode::BAD_REQUEST, "invalid_amount"),
    };
    let resource_url = match Url::parse(&request.resource_url) {
        Ok(url) if url.username().is_empty() && url.password().is_none() => url,
        _ => return reserve_error(StatusCode::BAD_REQUEST, "invalid_resource_url"),
    };
    if !is_safe_resource_url(&resource_url) {
        return reserve_error(StatusCode::FORBIDDEN, "insecure_resource_url");
    }

    let (tenant_id, environment_id) = match authenticate_gateway(&state.pool, &headers).await {
        Ok(scope) => scope,
        Err(status) => return error(status, "unauthorized"),
    };

    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    };
    if sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(tenant_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
    }

    // Serialize reservations per tenant/environment without granting the
    // runtime role write privileges on the environments table.
    let lock_key = format!("x402-guard:{tenant_id}:{environment_id}");
    if sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(lock_key)
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "environment_unavailable");
    }

    let policy_row = match sqlx::query(
        "SELECT version, document FROM policies WHERE tenant_id = $1 AND environment_id = $2 \
         ORDER BY version DESC LIMIT 1",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .fetch_optional(&mut *tx)
    .await
    {
        Ok(Some(row)) => row,
        Ok(None) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "policy_not_configured"),
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "policy_unavailable"),
    };
    let policy_version: i64 = match sqlx::Row::try_get(&policy_row, "version") {
        Ok(value) => value,
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "policy_unavailable"),
    };
    let document: SqlJson<PolicyDocument> = match sqlx::Row::try_get(&policy_row, "document") {
        Ok(value) => value,
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "policy_unavailable"),
    };
    let policy = document.0;

    if !policy
        .allowed_schemes
        .iter()
        .any(|value| value == &request.scheme)
    {
        return reserve_error(StatusCode::FORBIDDEN, "unsupported_scheme");
    }
    if !policy
        .allowed_networks
        .iter()
        .any(|value| value == &request.network)
    {
        return reserve_error(StatusCode::FORBIDDEN, "unsupported_network");
    }
    if !policy
        .allowed_assets
        .iter()
        .any(|value| value.eq_ignore_ascii_case(&request.asset))
    {
        return reserve_error(StatusCode::FORBIDDEN, "asset_not_allowed");
    }
    if !policy
        .allowed_recipients
        .iter()
        .any(|value| value.eq_ignore_ascii_case(&request.pay_to))
    {
        return reserve_error(StatusCode::FORBIDDEN, "recipient_not_allowed");
    }
    if amount_atomic > policy.max_per_payment_atomic {
        return reserve_error(StatusCode::FORBIDDEN, "per_payment_limit_exceeded");
    }

    let intent_bytes = match serde_json::to_vec(&(tenant_id, environment_id, &request)) {
        Ok(bytes) => bytes,
        Err(_) => return reserve_error(StatusCode::BAD_REQUEST, "invalid_request"),
    };
    let intent_hash = Sha256::digest(intent_bytes).to_vec();
    let existing_attempt = sqlx::query(
        "SELECT id, decision, intent_hash, reservation_id, policy_version FROM payment_attempts \
         WHERE tenant_id = $1 AND environment_id = $2 AND idempotency_key = $3 FOR UPDATE",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .bind(&request.idempotency_key)
    .fetch_optional(&mut *tx)
    .await;
    let (existing_attempt_id, approved_by_human) = match existing_attempt {
        Ok(Some(row)) => {
            let existing_hash: Option<Vec<u8>> = match sqlx::Row::try_get(&row, "intent_hash") {
                Ok(value) => value,
                Err(_) => {
                    return reserve_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "reservation_unavailable",
                    );
                }
            };
            if existing_hash.as_deref() != Some(intent_hash.as_slice()) {
                return reserve_error(StatusCode::CONFLICT, "idempotency_intent_mismatch");
            }
            let decision: String = match sqlx::Row::try_get(&row, "decision") {
                Ok(value) => value,
                Err(_) => {
                    return reserve_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "reservation_unavailable",
                    );
                }
            };
            let approved_policy_version: i64 = match sqlx::Row::try_get(&row, "policy_version") {
                Ok(value) => value,
                Err(_) => {
                    return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable");
                }
            };
            if decision == "approval" && approved_policy_version != policy_version {
                return reserve_error(StatusCode::CONFLICT, "policy_changed_since_approval");
            }
            let existing_reservation: Option<Uuid> =
                match sqlx::Row::try_get(&row, "reservation_id") {
                    Ok(value) => value,
                    Err(_) => {
                        return reserve_error(
                            StatusCode::SERVICE_UNAVAILABLE,
                            "reservation_unavailable",
                        );
                    }
                };
            if decision != "approval" {
                let _ = existing_reservation;
                return reserve_error(StatusCode::CONFLICT, "idempotency_key_already_used");
            }
            let attempt_id: Uuid = match sqlx::Row::try_get(&row, "id") {
                Ok(value) => value,
                Err(_) => {
                    return reserve_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "reservation_unavailable",
                    );
                }
            };
            let approval = sqlx::query(
                "SELECT id, status, expires_at > now() AS active FROM approval_requests \
                 WHERE tenant_id = $1 AND payment_attempt_id = $2",
            )
            .bind(tenant_id)
            .bind(attempt_id)
            .fetch_optional(&mut *tx)
            .await;
            match approval {
                Ok(Some(approval_row)) => {
                    let approval_id: Uuid = match sqlx::Row::try_get(&approval_row, "id") {
                        Ok(value) => value,
                        Err(_) => {
                            return reserve_error(
                                StatusCode::SERVICE_UNAVAILABLE,
                                "reservation_unavailable",
                            );
                        }
                    };
                    let approval_status: String = match sqlx::Row::try_get(&approval_row, "status")
                    {
                        Ok(value) => value,
                        Err(_) => {
                            return reserve_error(
                                StatusCode::SERVICE_UNAVAILABLE,
                                "reservation_unavailable",
                            );
                        }
                    };
                    let active: bool = match sqlx::Row::try_get(&approval_row, "active") {
                        Ok(value) => value,
                        Err(_) => {
                            return reserve_error(
                                StatusCode::SERVICE_UNAVAILABLE,
                                "reservation_unavailable",
                            );
                        }
                    };
                    match approval_status.as_str() {
                        "approved" if active => (Some(attempt_id), true),
                        "pending" if active => {
                            return approval_required("awaiting_human", approval_id);
                        }
                        "denied" => return reserve_error(StatusCode::FORBIDDEN, "approval_denied"),
                        _ => return reserve_error(StatusCode::FORBIDDEN, "approval_expired"),
                    }
                }
                Ok(None) => {
                    return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable");
                }
                Err(_) => {
                    return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable");
                }
            }
        }
        Ok(None) => (None, false),
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    };

    let existing = sqlx::query(
        "SELECT id FROM budget_reservations WHERE tenant_id = $1 AND environment_id = $2 \
         AND idempotency_key = $3",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .bind(&request.idempotency_key)
    .fetch_optional(&mut *tx)
    .await;
    match existing {
        Ok(Some(_)) => return reserve_error(StatusCode::CONFLICT, "idempotency_key_already_used"),
        Ok(None) => {}
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    }

    if !approved_by_human && policy.require_approval_for_first_recipient {
        let previously_paid = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM payment_attempts WHERE tenant_id = $1 \
             AND environment_id = $2 AND lower(pay_to) = lower($3) AND status = 'settled')",
        )
        .bind(tenant_id)
        .bind(environment_id)
        .bind(&request.pay_to)
        .fetch_one(&mut *tx)
        .await;
        match previously_paid {
            Ok(false) => {
                let approval_id = match create_approval(
                    &mut tx,
                    tenant_id,
                    environment_id,
                    policy_version,
                    &request,
                    &intent_hash,
                    &resource_url.origin().ascii_serialization(),
                    "first_recipient",
                )
                .await
                {
                    Ok(id) => id,
                    Err(_) => {
                        return reserve_error(
                            StatusCode::SERVICE_UNAVAILABLE,
                            "approval_unavailable",
                        );
                    }
                };
                if tx.commit().await.is_err() {
                    return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable");
                }
                return approval_required("first_recipient", approval_id);
            }
            Ok(true) => {}
            Err(_) => {
                return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
            }
        }
    }

    if !approved_by_human && policy.require_approval_for_price_spike {
        let previous_max = sqlx::query_scalar::<_, Option<String>>(
            "SELECT MAX(amount_atomic)::text FROM budget_reservations WHERE tenant_id = $1 \
             AND environment_id = $2 AND network = $3 AND lower(asset) = lower($4) \
             AND lower(pay_to) = lower($5) AND status = 'settled' \
             AND created_at >= now() - interval '30 days'",
        )
        .bind(tenant_id)
        .bind(environment_id)
        .bind(&request.network)
        .bind(&request.asset)
        .bind(&request.pay_to)
        .fetch_one(&mut *tx)
        .await;
        match previous_max {
            Ok(Some(value)) => match value.parse::<u128>() {
                Ok(previous) if amount_atomic > previous.saturating_mul(2) => {
                    let approval_id = match create_approval(
                        &mut tx,
                        tenant_id,
                        environment_id,
                        policy_version,
                        &request,
                        &intent_hash,
                        &resource_url.origin().ascii_serialization(),
                        "price_spike",
                    )
                    .await
                    {
                        Ok(id) => id,
                        Err(_) => {
                            return reserve_error(
                                StatusCode::SERVICE_UNAVAILABLE,
                                "approval_unavailable",
                            );
                        }
                    };
                    if tx.commit().await.is_err() {
                        return reserve_error(
                            StatusCode::SERVICE_UNAVAILABLE,
                            "approval_unavailable",
                        );
                    }
                    return approval_required("price_spike", approval_id);
                }
                Ok(_) => {}
                Err(_) => {
                    return reserve_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "reservation_unavailable",
                    );
                }
            },
            Ok(None) => {}
            Err(_) => {
                return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
            }
        }
    }

    let origin = resource_url.origin().ascii_serialization();
    let endpoint_hash =
        Sha256::digest(format!("{}{}", origin, resource_url.path()).as_bytes()).to_vec();
    let current_hour = sum_reservations(
        &mut tx,
        tenant_id,
        environment_id,
        &request.network,
        &request.asset,
        "1 hour",
    )
    .await;
    let current_day = sum_reservations(
        &mut tx,
        tenant_id,
        environment_id,
        &request.network,
        &request.asset,
        "1 day",
    )
    .await;
    let (current_hour, current_day) = match (current_hour, current_day) {
        (Ok(hour), Ok(day)) => (hour, day),
        _ => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    };
    if current_hour
        .checked_add(amount_atomic)
        .is_none_or(|value| value > policy.max_hourly_atomic)
    {
        return reserve_error(StatusCode::FORBIDDEN, "hourly_budget_exceeded");
    }
    if current_day
        .checked_add(amount_atomic)
        .is_none_or(|value| value > policy.max_daily_atomic)
    {
        return reserve_error(StatusCode::FORBIDDEN, "daily_budget_exceeded");
    }

    let endpoint_attempts = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM budget_reservations WHERE tenant_id = $1 AND environment_id = $2 \
         AND endpoint_hash = $3 AND created_at >= now() - interval '10 seconds' \
         AND (status IN ('signing', 'settled') OR (status = 'reserved' AND expires_at > now()))",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .bind(&endpoint_hash)
    .fetch_one(&mut *tx)
    .await;
    match endpoint_attempts {
        Ok(count) if count >= i64::from(policy.max_endpoint_attempts) => {
            let attempt_id = Uuid::new_v4();
            if sqlx::query(
                "INSERT INTO payment_attempts (id, tenant_id, environment_id, agent_id, task_id, customer_id, \
                 resource_origin, network, asset, pay_to, amount_atomic, decision, status, policy_version, \
                 idempotency_key, intent_hash) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11::numeric, 'deny', 'blocked', $12, $13, $14)",
            )
            .bind(attempt_id)
            .bind(tenant_id)
            .bind(environment_id)
            .bind(&request.agent_id)
            .bind(&request.task_id)
            .bind(&request.customer_id)
            .bind(&origin)
            .bind(&request.network)
            .bind(&request.asset)
            .bind(&request.pay_to)
            .bind(&request.amount_atomic)
            .bind(policy_version)
            .bind(&request.idempotency_key)
            .bind(&intent_hash)
            .execute(&mut *tx)
            .await
            .is_err()
            {
                return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
            }
            if tx.commit().await.is_err() {
                return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
            }
            return reserve_error(StatusCode::FORBIDDEN, "repeat_circuit_breaker");
        }
        Ok(_) => {}
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    }

    let reservation_id = Uuid::new_v4();
    let inserted = sqlx::query(
        "INSERT INTO budget_reservations (id, tenant_id, environment_id, idempotency_key, intent_hash, \
         policy_version, network, asset, pay_to, amount_atomic, endpoint_hash, status, expires_at, \
         agent_id, task_id, customer_id, resource_origin, scheme) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10::numeric, $11, 'reserved', \
         now() + interval '2 minutes', $12, $13, $14, $15, $16)",
    )
    .bind(reservation_id)
    .bind(tenant_id)
    .bind(environment_id)
    .bind(&request.idempotency_key)
    .bind(&intent_hash)
    .bind(policy_version)
    .bind(&request.network)
    .bind(&request.asset)
    .bind(&request.pay_to)
    .bind(amount_atomic.to_string())
    .bind(endpoint_hash)
    .bind(&request.agent_id)
    .bind(&request.task_id)
    .bind(&request.customer_id)
    .bind(origin)
    .bind(&request.scheme)
    .execute(&mut *tx)
    .await;
    if inserted.is_err() {
        return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
    }
    if let Some(attempt_id) = existing_attempt_id {
        if sqlx::query(
            "UPDATE payment_attempts SET decision = 'allow', reservation_id = $1 \
             WHERE tenant_id = $2 AND id = $3 AND decision = 'approval'",
        )
        .bind(reservation_id)
        .bind(tenant_id)
        .bind(attempt_id)
        .execute(&mut *tx)
        .await
        .is_err()
        {
            return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
        }
    }
    if tx.commit().await.is_err() {
        return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
    }
    (
        StatusCode::CREATED,
        Json(ReserveResponse {
            decision: "allow",
            reason: "reserved",
            reservation_id: Some(reservation_id),
            approval_id: None,
        }),
    )
        .into_response()
}

fn is_canonical_amount(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 39
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && (value == "0" || !value.starts_with('0'))
}

async fn claim_signing(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(reservation_id): Path<Uuid>,
) -> Response {
    let (tenant_id, environment_id) = match authenticate_gateway(&state.pool, &headers).await {
        Ok(scope) => scope,
        Err(status) => return error(status, "unauthorized"),
    };
    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    };
    if set_tenant(&mut tx, tenant_id).await.is_err() {
        return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
    }
    let row = sqlx::query(
        "SELECT status, expires_at > now() AS active, agent_id, task_id, customer_id, resource_origin, \
         scheme, network, asset, pay_to, amount_atomic::text AS amount_atomic, policy_version \
         FROM budget_reservations \
         WHERE tenant_id = $1 AND environment_id = $2 AND id = $3 FOR UPDATE",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .bind(reservation_id)
    .fetch_optional(&mut *tx)
    .await;
    let row = match row {
        Ok(Some(row)) => row,
        Ok(None) => return reserve_error(StatusCode::NOT_FOUND, "reservation_not_found"),
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    };
    let status: String = match sqlx::Row::try_get(&row, "status") {
        Ok(value) => value,
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    };
    let active: bool = match sqlx::Row::try_get(&row, "active") {
        Ok(value) => value,
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    };
    if status != "reserved" || !active {
        return reserve_error(StatusCode::CONFLICT, "reservation_not_claimable");
    }
    if sqlx::query(
        "UPDATE budget_reservations SET status = 'signing', expires_at = 'infinity'::timestamptz \
         WHERE tenant_id = $1 AND environment_id = $2 AND id = $3",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .bind(reservation_id)
    .execute(&mut *tx)
    .await
    .is_err()
    {
        return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
    }
    let has_attempt = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM payment_attempts WHERE tenant_id = $1 AND reservation_id = $2)",
    )
    .bind(tenant_id)
    .bind(reservation_id)
    .fetch_one(&mut *tx)
    .await;
    match has_attempt {
        Ok(false) => {
            let amount_atomic: String = match sqlx::Row::try_get(&row, "amount_atomic") {
                Ok(value) => value,
                Err(_) => {
                    return reserve_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "reservation_unavailable",
                    );
                }
            };
            let metadata = (|| -> Result<_, sqlx::Error> {
                Ok((
                    sqlx::Row::try_get::<String, _>(&row, "agent_id")?,
                    sqlx::Row::try_get::<Option<String>, _>(&row, "task_id")?,
                    sqlx::Row::try_get::<Option<String>, _>(&row, "customer_id")?,
                    sqlx::Row::try_get::<String, _>(&row, "resource_origin")?,
                    sqlx::Row::try_get::<String, _>(&row, "network")?,
                    sqlx::Row::try_get::<String, _>(&row, "asset")?,
                    sqlx::Row::try_get::<String, _>(&row, "pay_to")?,
                    sqlx::Row::try_get::<i64, _>(&row, "policy_version")?,
                ))
            })();
            let (
                agent_id,
                task_id,
                customer_id,
                resource_origin,
                network,
                asset,
                pay_to,
                policy_version,
            ) = match metadata {
                Ok(values) => values,
                Err(_) => {
                    return reserve_error(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "reservation_unavailable",
                    );
                }
            };
            let inserted = sqlx::query(
                "INSERT INTO payment_attempts (id, tenant_id, environment_id, reservation_id, \
                 agent_id, task_id, customer_id, resource_origin, network, asset, pay_to, amount_atomic, \
                 decision, status, policy_version) \
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12::numeric, 'allow', 'pending', $13)",
            )
            .bind(Uuid::new_v4())
            .bind(tenant_id)
            .bind(environment_id)
            .bind(reservation_id)
            .bind(agent_id)
            .bind(task_id)
            .bind(customer_id)
            .bind(resource_origin)
            .bind(network)
            .bind(asset)
            .bind(pay_to)
            .bind(amount_atomic)
            .bind(policy_version)
            .execute(&mut *tx)
            .await;
            if inserted.is_err() {
                return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
            }
        }
        Ok(true) => {}
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    }
    if tx.commit().await.is_err() {
        return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
    }
    (
        StatusCode::OK,
        Json(ReserveResponse {
            decision: "allow",
            reason: "signing_claimed",
            reservation_id: Some(reservation_id),
            approval_id: None,
        }),
    )
        .into_response()
}

#[derive(Deserialize)]
struct OutcomeRequest {
    status: String,
    transaction_hash: Option<String>,
}

#[derive(Serialize)]
struct OutcomeResponse {
    status: String,
    reservation_id: Uuid,
}

async fn record_outcome(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(reservation_id): Path<Uuid>,
    Json(request): Json<OutcomeRequest>,
) -> Response {
    let outcome_status = match request.status.as_str() {
        "pending" | "settled" | "failed" => request.status.as_str(),
        _ => return reserve_error(StatusCode::BAD_REQUEST, "invalid_outcome"),
    };
    if let Some(hash) = &request.transaction_hash {
        if hash.len() != 66
            || !hash.starts_with("0x")
            || !hash[2..].bytes().all(|b| b.is_ascii_hexdigit())
        {
            return reserve_error(StatusCode::BAD_REQUEST, "invalid_transaction_hash");
        }
    }
    if outcome_status == "settled" && request.transaction_hash.is_none() {
        return reserve_error(StatusCode::BAD_REQUEST, "transaction_hash_required");
    }
    let (tenant_id, environment_id) = match authenticate_gateway(&state.pool, &headers).await {
        Ok(scope) => scope,
        Err(status) => return error(status, "unauthorized"),
    };
    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    };
    if set_tenant(&mut tx, tenant_id).await.is_err() {
        return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
    }
    let row = sqlx::query(
        "SELECT status, agent_id, task_id, customer_id, resource_origin, network, asset, pay_to, \
         amount_atomic::text AS amount_atomic, policy_version FROM budget_reservations \
         WHERE tenant_id = $1 AND environment_id = $2 AND id = $3 FOR UPDATE",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .bind(reservation_id)
    .fetch_optional(&mut *tx)
    .await;
    let row = match row {
        Ok(Some(row)) => row,
        Ok(None) => return reserve_error(StatusCode::NOT_FOUND, "reservation_not_found"),
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    };
    let reservation_status: String = match sqlx::Row::try_get(&row, "status") {
        Ok(value) => value,
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    };
    if reservation_status != "signing"
        && reservation_status != "settled"
        && reservation_status != "released"
    {
        return reserve_error(StatusCode::CONFLICT, "reservation_not_signing");
    }
    let existing = sqlx::query(
        "SELECT status FROM payment_attempts WHERE tenant_id = $1 AND reservation_id = $2 FOR UPDATE",
    )
    .bind(tenant_id)
    .bind(reservation_id)
    .fetch_optional(&mut *tx)
    .await;
    let existing_status: Option<String> = match existing {
        Ok(Some(row)) => match sqlx::Row::try_get(&row, "status") {
            Ok(value) => Some(value),
            Err(_) => {
                return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
            }
        },
        Ok(None) => None,
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    };
    let attempt_status = if outcome_status == "pending" {
        "pending"
    } else {
        outcome_status
    };
    if let Some(current) = &existing_status {
        if current != "pending" && current != attempt_status {
            return reserve_error(StatusCode::CONFLICT, "outcome_already_recorded");
        }
    }
    let amount_atomic: String = match sqlx::Row::try_get(&row, "amount_atomic") {
        Ok(value) => value,
        Err(_) => return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable"),
    };
    let metadata: Result<
        (
            String,
            Option<String>,
            Option<String>,
            String,
            String,
            String,
            String,
            i64,
        ),
        sqlx::Error,
    > = (|| {
        Ok((
            sqlx::Row::try_get(&row, "agent_id")?,
            sqlx::Row::try_get(&row, "task_id")?,
            sqlx::Row::try_get(&row, "customer_id")?,
            sqlx::Row::try_get(&row, "resource_origin")?,
            sqlx::Row::try_get(&row, "network")?,
            sqlx::Row::try_get(&row, "asset")?,
            sqlx::Row::try_get(&row, "pay_to")?,
            sqlx::Row::try_get(&row, "policy_version")?,
        ))
    })();
    let (agent_id, task_id, customer_id, resource_origin, network, asset, pay_to, policy_version) =
        match metadata {
            Ok(values) => values,
            Err(_) => {
                return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
            }
        };
    if existing_status.is_none() {
        let inserted = sqlx::query(
            "INSERT INTO payment_attempts (id, tenant_id, environment_id, reservation_id, agent_id, \
             task_id, customer_id, resource_origin, network, asset, pay_to, amount_atomic, decision, \
             status, transaction_hash, policy_version) \
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12::numeric, 'allow', $13, $14, $15)",
        )
        .bind(Uuid::new_v4())
        .bind(tenant_id)
        .bind(environment_id)
        .bind(reservation_id)
        .bind(agent_id)
        .bind(task_id)
        .bind(customer_id)
        .bind(resource_origin)
        .bind(network)
        .bind(asset)
        .bind(pay_to)
        .bind(amount_atomic)
        .bind(attempt_status)
        .bind(&request.transaction_hash)
        .bind(policy_version)
        .execute(&mut *tx)
        .await;
        if inserted.is_err() {
            return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
        }
    } else if let Some(current) = &existing_status {
        if current == "pending" && attempt_status != "pending" {
            let updated = sqlx::query(
                "UPDATE payment_attempts SET status = $1, transaction_hash = COALESCE($2, transaction_hash), updated_at = now() \
                 WHERE tenant_id = $3 AND reservation_id = $4 AND status = 'pending'",
            )
            .bind(attempt_status)
            .bind(&request.transaction_hash)
            .bind(tenant_id)
            .bind(reservation_id)
            .execute(&mut *tx)
            .await;
            if updated.is_err() {
                return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
            }
        }
    }
    if outcome_status == "settled" {
        if sqlx::query(
            "UPDATE budget_reservations SET status = 'settled' WHERE tenant_id = $1 AND id = $2",
        )
        .bind(tenant_id)
        .bind(reservation_id)
        .execute(&mut *tx)
        .await
        .is_err()
        {
            return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
        }
    } else if outcome_status == "failed" {
        if sqlx::query(
            "UPDATE budget_reservations SET status = 'released' WHERE tenant_id = $1 AND id = $2",
        )
        .bind(tenant_id)
        .bind(reservation_id)
        .execute(&mut *tx)
        .await
        .is_err()
        {
            return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
        }
    }
    if tx.commit().await.is_err() {
        return reserve_error(StatusCode::SERVICE_UNAVAILABLE, "reservation_unavailable");
    }
    (
        StatusCode::OK,
        Json(OutcomeResponse {
            status: outcome_status.to_owned(),
            reservation_id,
        }),
    )
        .into_response()
}

async fn sum_reservations(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: Uuid,
    environment_id: Uuid,
    network: &str,
    asset: &str,
    window: &'static str,
) -> Result<u128, ()> {
    let query = match window {
        "1 hour" => {
            "SELECT COALESCE(SUM(amount_atomic), 0)::text FROM budget_reservations \
             WHERE tenant_id = $1 AND environment_id = $2 AND network = $3 AND lower(asset) = lower($4) \
             AND created_at >= now() - interval '1 hour' \
             AND (status IN ('signing', 'settled') OR (status = 'reserved' AND expires_at > now()))"
        }
        "1 day" => {
            "SELECT COALESCE(SUM(amount_atomic), 0)::text FROM budget_reservations \
             WHERE tenant_id = $1 AND environment_id = $2 AND network = $3 AND lower(asset) = lower($4) \
             AND created_at >= now() - interval '1 day' \
             AND (status IN ('signing', 'settled') OR (status = 'reserved' AND expires_at > now()))"
        }
        _ => return Err(()),
    };
    let total: String = sqlx::query_scalar(query)
        .bind(tenant_id)
        .bind(environment_id)
        .bind(network)
        .bind(asset)
        .fetch_one(&mut **tx)
        .await
        .map_err(|_| ())?;
    total.parse().map_err(|_| ())
}

async fn create_approval(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: Uuid,
    environment_id: Uuid,
    policy_version: i64,
    request: &ReserveRequest,
    intent_hash: &[u8],
    resource_origin: &str,
    reason: &str,
) -> Result<Uuid, sqlx::Error> {
    let payment_attempt_id = Uuid::new_v4();
    let approval_id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO payment_attempts (id, tenant_id, environment_id, agent_id, task_id, customer_id, \
         resource_origin, network, asset, pay_to, amount_atomic, decision, status, policy_version, \
         idempotency_key, intent_hash) \
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11::numeric, 'approval', 'pending', $12, $13, $14)",
    )
    .bind(payment_attempt_id)
    .bind(tenant_id)
    .bind(environment_id)
    .bind(&request.agent_id)
    .bind(&request.task_id)
    .bind(&request.customer_id)
    .bind(resource_origin)
    .bind(&request.network)
    .bind(&request.asset)
    .bind(&request.pay_to)
    .bind(&request.amount_atomic)
    .bind(policy_version)
    .bind(&request.idempotency_key)
    .bind(intent_hash)
    .execute(&mut **tx)
    .await?;

    sqlx::query(
        "INSERT INTO approval_requests (id, tenant_id, environment_id, payment_attempt_id, reason, status, expires_at) \
         VALUES ($1, $2, $3, $4, $5, 'pending', now() + interval '15 minutes')",
    )
    .bind(approval_id)
    .bind(tenant_id)
    .bind(environment_id)
    .bind(payment_attempt_id)
    .bind(reason)
    .execute(&mut **tx)
    .await?;
    Ok(approval_id)
}

fn is_safe_resource_url(url: &Url) -> bool {
    if url.scheme() == "https" {
        return true;
    }
    if url.scheme() != "http" {
        return false;
    }
    match url.host_str() {
        Some("localhost") => true,
        Some(host) if is_development_http_host(host) => true,
        Some(host) => host.parse::<IpAddr>().is_ok_and(|ip| match ip {
            IpAddr::V4(ip) => ip.is_loopback() || ip == Ipv4Addr::LOCALHOST,
            IpAddr::V6(ip) => ip.is_loopback() || ip == Ipv6Addr::LOCALHOST,
        }),
        None => false,
    }
}

fn is_development_http_host(host: &str) -> bool {
    env::var("X402_GUARD_DEV_HTTP_HOSTS")
        .ok()
        .is_some_and(|configured| {
            configured
                .split(',')
                .map(str::trim)
                .any(|allowed| !allowed.is_empty() && allowed.eq_ignore_ascii_case(host))
        })
}

async fn authenticate_gateway(
    pool: &PgPool,
    headers: &HeaderMap,
) -> Result<(Uuid, Uuid), StatusCode> {
    let token = bearer_token(headers).ok_or(StatusCode::UNAUTHORIZED)?;
    let token_hash = Sha256::digest(token.as_bytes()).to_vec();
    let row = sqlx::query("SELECT tenant_id, environment_id FROM resolve_gateway_credential($1)")
        .bind(token_hash)
        .fetch_optional(pool)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let tenant_id =
        sqlx::Row::try_get(&row, "tenant_id").map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let environment_id =
        sqlx::Row::try_get(&row, "environment_id").map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    Ok((tenant_id, environment_id))
}

async fn set_tenant(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tenant_id: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(tenant_id.to_string())
        .execute(&mut **tx)
        .await?;
    Ok(())
}

fn reserve_error(status: StatusCode, reason: &'static str) -> Response {
    (
        status,
        Json(ReserveResponse {
            decision: "deny",
            reason,
            reservation_id: None,
            approval_id: None,
        }),
    )
        .into_response()
}

fn approval_required(reason: &'static str, approval_id: Uuid) -> Response {
    (
        StatusCode::ACCEPTED,
        Json(ReserveResponse {
            decision: "approval_required",
            reason,
            reservation_id: None,
            approval_id: Some(approval_id),
        }),
    )
        .into_response()
}

async fn live() -> &'static str {
    "ok"
}

async fn ready(State(state): State<AppState>) -> Response {
    match sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(&state.pool)
        .await
    {
        Ok(_) => (StatusCode::OK, "ready").into_response(),
        Err(_) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(ErrorResponse {
                error: "database_unavailable",
            }),
        )
            .into_response(),
    }
}

async fn get_gateway_policy(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(token) = bearer_token(&headers) else {
        return error(StatusCode::UNAUTHORIZED, "unauthorized");
    };
    let token_hash = Sha256::digest(token.as_bytes()).to_vec();

    // The credential resolver is deliberately the only cross-tenant lookup.
    // It returns a tenant/environment pair; callers cannot choose either ID.
    let scope =
        match sqlx::query("SELECT tenant_id, environment_id FROM resolve_gateway_credential($1)")
            .bind(token_hash)
            .fetch_optional(&state.pool)
            .await
        {
            Ok(Some(row)) => row,
            Ok(None) => return error(StatusCode::UNAUTHORIZED, "unauthorized"),
            Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "authorization_unavailable"),
        };

    let tenant_id: Uuid = match sqlx::Row::try_get(&scope, "tenant_id") {
        Ok(value) => value,
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "authorization_unavailable"),
    };
    let environment_id: Uuid = match sqlx::Row::try_get(&scope, "environment_id") {
        Ok(value) => value,
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "authorization_unavailable"),
    };

    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "policy_unavailable"),
    };
    if sqlx::query("SELECT set_config('app.tenant_id', $1, true)")
        .bind(tenant_id.to_string())
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "policy_unavailable");
    }

    let policy = sqlx::query(
        "SELECT version, document FROM policies \
         WHERE tenant_id = $1 AND environment_id = $2 \
         ORDER BY version DESC LIMIT 1",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .fetch_optional(&mut *tx)
    .await;

    let response = match policy {
        Ok(Some(row)) => {
            let version: i64 = match sqlx::Row::try_get(&row, "version") {
                Ok(value) => value,
                Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "policy_unavailable"),
            };
            let document: SqlJson<serde_json::Value> = match sqlx::Row::try_get(&row, "document") {
                Ok(value) => value,
                Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "policy_unavailable"),
            };
            PolicyResponse {
                environment_id,
                version,
                policy: document.0,
            }
        }
        Ok(None) => return error(StatusCode::SERVICE_UNAVAILABLE, "policy_not_configured"),
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "policy_unavailable"),
    };

    if tx.commit().await.is_err() {
        return error(StatusCode::SERVICE_UNAVAILABLE, "policy_unavailable");
    }
    (StatusCode::OK, Json(response)).into_response()
}

async fn list_gateway_payments(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<PaymentListQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(100).clamp(1, 200);
    if query.status.as_ref().is_some_and(|status| {
        !["pending", "settled", "failed", "blocked"].contains(&status.as_str())
    }) {
        return error(StatusCode::BAD_REQUEST, "invalid_status_filter");
    }
    let (tenant_id, environment_id) = match authenticate_gateway(&state.pool, &headers).await {
        Ok(scope) => scope,
        Err(status) => return error(status, "unauthorized"),
    };
    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "ledger_unavailable"),
    };
    if set_tenant(&mut tx, tenant_id).await.is_err() {
        return error(StatusCode::SERVICE_UNAVAILABLE, "ledger_unavailable");
    }
    let search = query
        .search
        .map(|value| value.chars().take(100).collect::<String>());
    let rows = sqlx::query(
        "SELECT id, (extract(epoch FROM created_at) * 1000)::bigint AS created_at, \
         (extract(epoch FROM updated_at) * 1000)::bigint AS finalized_at, agent_id, task_id, customer_id, \
         resource_origin, pay_to, network, asset, amount_atomic::text AS amount_atomic, status, \
         transaction_hash, NULL::text AS reason FROM payment_attempts \
         WHERE tenant_id = $1 AND environment_id = $2 AND ($3::text IS NULL OR status = $3) \
         AND ($4::text IS NULL OR concat_ws(' ', agent_id, task_id, customer_id, resource_origin, pay_to) ILIKE '%' || $4 || '%') \
         ORDER BY created_at DESC LIMIT $5",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .bind(&query.status)
    .bind(search)
    .bind(limit)
    .fetch_all(&mut *tx)
    .await;
    let rows = match rows {
        Ok(rows) => rows,
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "ledger_unavailable"),
    };
    let mut payments = Vec::with_capacity(rows.len());
    for row in rows {
        let amount_atomic: String = match sqlx::Row::try_get(&row, "amount_atomic") {
            Ok(value) => value,
            Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "ledger_unavailable"),
        };
        let amount_usd = amount_atomic.parse::<u128>().unwrap_or_default() as f64 / 1_000_000.0;
        let parsed = (|| -> Result<GatewayPayment, sqlx::Error> {
            Ok(GatewayPayment {
                id: sqlx::Row::try_get(&row, "id")?,
                created_at: sqlx::Row::try_get(&row, "created_at")?,
                finalized_at: sqlx::Row::try_get(&row, "finalized_at")?,
                agent_id: sqlx::Row::try_get(&row, "agent_id")?,
                task_id: sqlx::Row::try_get(&row, "task_id")?,
                customer_id: sqlx::Row::try_get(&row, "customer_id")?,
                resource_url: sqlx::Row::try_get(&row, "resource_origin")?,
                pay_to: sqlx::Row::try_get(&row, "pay_to")?,
                network: sqlx::Row::try_get(&row, "network")?,
                asset: sqlx::Row::try_get(&row, "asset")?,
                amount_atomic,
                amount_usd,
                status: sqlx::Row::try_get(&row, "status")?,
                reason: sqlx::Row::try_get(&row, "reason")?,
                tx_hash: sqlx::Row::try_get(&row, "transaction_hash")?,
            })
        })();
        match parsed {
            Ok(payment) => payments.push(payment),
            Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "ledger_unavailable"),
        }
    }
    if tx.commit().await.is_err() {
        return error(StatusCode::SERVICE_UNAVAILABLE, "ledger_unavailable");
    }
    Json(serde_json::json!({ "rows": payments })).into_response()
}

async fn gateway_summary(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let (tenant_id, environment_id) = match authenticate_gateway(&state.pool, &headers).await {
        Ok(scope) => scope,
        Err(status) => return error(status, "unauthorized"),
    };
    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "ledger_unavailable"),
    };
    if set_tenant(&mut tx, tenant_id).await.is_err() {
        return error(StatusCode::SERVICE_UNAVAILABLE, "ledger_unavailable");
    }
    if sqlx::query(
        "UPDATE approval_requests SET status = 'expired' WHERE tenant_id = $1 AND environment_id = $2 \
         AND status = 'pending' AND expires_at <= now()",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .execute(&mut *tx)
    .await
    .is_err()
        || sqlx::query(
            "UPDATE payment_attempts SET decision = 'deny', status = 'blocked', updated_at = now() \
             WHERE tenant_id = $1 AND environment_id = $2 AND decision = 'approval' AND status = 'pending' \
             AND id IN (SELECT payment_attempt_id FROM approval_requests WHERE tenant_id = $1 AND environment_id = $2 AND status = 'expired')",
        )
        .bind(tenant_id)
        .bind(environment_id)
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "ledger_unavailable");
    }
    let row = sqlx::query(
        "SELECT count(*)::bigint AS total_entries, \
         COALESCE(SUM(CASE WHEN status = 'settled' AND created_at >= now() - interval '24 hours' \
         THEN amount_atomic ELSE 0 END), 0)::text AS settled_atomic, \
         COALESCE(SUM(CASE WHEN status = 'pending' THEN amount_atomic ELSE 0 END), 0)::text AS pending_atomic, \
         count(*) FILTER (WHERE status IN ('failed', 'blocked') AND created_at >= now() - interval '24 hours')::bigint AS blocked_24h \
         FROM payment_attempts WHERE tenant_id = $1 AND environment_id = $2",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .fetch_one(&mut *tx)
    .await;
    let row = match row {
        Ok(row) => row,
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "ledger_unavailable"),
    };
    let summary = (|| -> Result<GatewaySummary, sqlx::Error> {
        let settled: String = sqlx::Row::try_get(&row, "settled_atomic")?;
        let pending: String = sqlx::Row::try_get(&row, "pending_atomic")?;
        Ok(GatewaySummary {
            total_entries: sqlx::Row::try_get(&row, "total_entries")?,
            settled_spend_24h: settled.parse::<u128>().unwrap_or_default() as f64 / 1_000_000.0,
            pending_amount: pending.parse::<u128>().unwrap_or_default() as f64 / 1_000_000.0,
            blocked_24h: sqlx::Row::try_get(&row, "blocked_24h")?,
        })
    })();
    let summary = match summary {
        Ok(summary) => summary,
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "ledger_unavailable"),
    };
    if tx.commit().await.is_err() {
        return error(StatusCode::SERVICE_UNAVAILABLE, "ledger_unavailable");
    }
    Json(summary).into_response()
}

async fn list_gateway_approvals(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let (tenant_id, environment_id) = match authenticate_gateway(&state.pool, &headers).await {
        Ok(scope) => scope,
        Err(status) => return error(status, "unauthorized"),
    };
    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable"),
    };
    if set_tenant(&mut tx, tenant_id).await.is_err() {
        return error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable");
    }
    let rows = sqlx::query(
        "SELECT a.id, a.reason, (extract(epoch FROM a.expires_at) * 1000)::bigint AS expires_at, \
         p.agent_id, p.task_id, p.customer_id, p.resource_origin, p.network, p.asset, p.pay_to, \
         p.amount_atomic::text AS amount_atomic FROM approval_requests a \
         JOIN payment_attempts p ON p.tenant_id = a.tenant_id AND p.id = a.payment_attempt_id \
         WHERE a.tenant_id = $1 AND a.environment_id = $2 AND a.status = 'pending' AND a.expires_at > now() \
         ORDER BY a.created_at DESC LIMIT 100",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .fetch_all(&mut *tx)
    .await;
    let rows = match rows {
        Ok(rows) => rows,
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable"),
    };
    let mut approvals = Vec::with_capacity(rows.len());
    for row in rows {
        let item = (|| -> Result<GatewayApproval, sqlx::Error> {
            Ok(GatewayApproval {
                id: sqlx::Row::try_get(&row, "id")?,
                reason: sqlx::Row::try_get(&row, "reason")?,
                expires_at: sqlx::Row::try_get(&row, "expires_at")?,
                agent_id: sqlx::Row::try_get(&row, "agent_id")?,
                task_id: sqlx::Row::try_get(&row, "task_id")?,
                customer_id: sqlx::Row::try_get(&row, "customer_id")?,
                resource_origin: sqlx::Row::try_get(&row, "resource_origin")?,
                network: sqlx::Row::try_get(&row, "network")?,
                asset: sqlx::Row::try_get(&row, "asset")?,
                pay_to: sqlx::Row::try_get(&row, "pay_to")?,
                amount_atomic: sqlx::Row::try_get(&row, "amount_atomic")?,
            })
        })();
        match item {
            Ok(item) => approvals.push(item),
            Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable"),
        }
    }
    if tx.commit().await.is_err() {
        return error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable");
    }
    let can_decide = env::var("APPROVAL_REVIEW_TOKEN").is_ok_and(|token| token.len() >= 32);
    Json(serde_json::json!({ "approvals": approvals, "can_decide": can_decide })).into_response()
}

async fn decide_gateway_approval(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(approval_id): Path<Uuid>,
    Json(request): Json<ApprovalDecisionRequest>,
) -> Response {
    let expected_review_token = match env::var("APPROVAL_REVIEW_TOKEN") {
        Ok(value) if value.len() >= 32 => value,
        _ => {
            return error(
                StatusCode::SERVICE_UNAVAILABLE,
                "approval_review_not_configured",
            );
        }
    };
    let supplied_review_token = match headers
        .get("x-approval-review-token")
        .and_then(|value| value.to_str().ok())
    {
        Some(value) => value,
        None => return error(StatusCode::UNAUTHORIZED, "approval_review_unauthorized"),
    };
    if !constant_time_secret_eq(supplied_review_token, &expected_review_token) {
        return error(StatusCode::UNAUTHORIZED, "approval_review_unauthorized");
    }
    let decision = match request.decision.as_str() {
        "approve" | "deny" => request.decision.as_str(),
        _ => return error(StatusCode::BAD_REQUEST, "invalid_approval_decision"),
    };
    let operator_email = request.operator_email.trim().to_lowercase();
    if operator_email.is_empty() || operator_email.len() > 320 {
        return error(StatusCode::BAD_REQUEST, "invalid_operator_email");
    }
    if request.note.as_ref().is_some_and(|note| note.len() > 500) {
        return error(StatusCode::BAD_REQUEST, "approval_note_too_long");
    }
    let (tenant_id, environment_id) = match authenticate_gateway(&state.pool, &headers).await {
        Ok(scope) => scope,
        Err(status) => return error(status, "unauthorized"),
    };
    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable"),
    };
    if set_tenant(&mut tx, tenant_id).await.is_err() {
        return error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable");
    }
    let operator_id = sqlx::query_scalar::<_, Uuid>(
        "SELECT u.id FROM app_users u JOIN memberships m ON m.user_id = u.id \
         WHERE m.tenant_id = $1 AND lower(u.email) = $2 AND m.role IN ('owner', 'admin', 'operator')",
    )
    .bind(tenant_id)
    .bind(&operator_email)
    .fetch_optional(&mut *tx)
    .await;
    let operator_id = match operator_id {
        Ok(Some(id)) => id,
        Ok(None) => return error(StatusCode::FORBIDDEN, "operator_not_authorized_for_tenant"),
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable"),
    };
    let updated = sqlx::query(
        "UPDATE approval_requests SET status = $1, decided_by = $2, decision_note = $3, decided_at = now() \
         WHERE tenant_id = $4 AND environment_id = $5 AND id = $6 AND status = 'pending' AND expires_at > now()",
    )
    .bind(if decision == "approve" { "approved" } else { "denied" })
    .bind(operator_id)
    .bind(request.note.as_deref())
    .bind(tenant_id)
    .bind(environment_id)
    .bind(approval_id)
    .execute(&mut *tx)
    .await;
    match updated {
        Ok(result) if result.rows_affected() == 1 => {}
        Ok(_) => return error(StatusCode::CONFLICT, "approval_not_pending_or_expired"),
        Err(_) => return error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable"),
    }
    if decision == "deny"
        && sqlx::query(
            "UPDATE payment_attempts SET decision = 'deny', status = 'blocked', updated_at = now() \
             WHERE tenant_id = $1 AND id = (SELECT payment_attempt_id FROM approval_requests WHERE tenant_id = $1 AND id = $2)",
        )
        .bind(tenant_id)
        .bind(approval_id)
        .execute(&mut *tx)
        .await
        .is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable");
    }
    if sqlx::query(
        "INSERT INTO audit_events (tenant_id, id, actor_user_id, action, object_type, object_id, metadata) \
         VALUES ($1, $2, $3, $4, 'approval_request', $5, jsonb_build_object('decision', $6))",
    )
    .bind(tenant_id)
    .bind(Uuid::new_v4())
    .bind(operator_id)
    .bind(format!("approval.{decision}"))
    .bind(approval_id.to_string())
    .bind(decision)
    .execute(&mut *tx)
    .await
    .is_err()
        || tx.commit().await.is_err()
    {
        return error(StatusCode::SERVICE_UNAVAILABLE, "approval_unavailable");
    }
    Json(serde_json::json!({ "id": approval_id, "decision": decision })).into_response()
}

fn constant_time_secret_eq(left: &str, right: &str) -> bool {
    let left_hash = Sha256::digest(left.as_bytes());
    let right_hash = Sha256::digest(right.as_bytes());
    left_hash
        .iter()
        .zip(right_hash.iter())
        .fold(0u8, |different, (a, b)| different | (a ^ b))
        == 0
}

fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .filter(|token| token.len() >= 32 && token.len() <= 512)
}

fn error(status: StatusCode, code: &'static str) -> Response {
    (status, Json(ErrorResponse { error: code })).into_response()
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}
