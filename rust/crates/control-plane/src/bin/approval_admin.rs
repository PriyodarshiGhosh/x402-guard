use std::{env, error::Error};

use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.len() < 2 || args.first().is_some_and(|v| v == "--help" || v == "-h") {
        eprintln!("usage: approval-admin list <operator-email>");
        eprintln!("       approval-admin decide <approval-id> <approve|deny> <operator-email>");
        eprintln!(
            "DATABASE_URL must be an operator/admin database connection; this CLI is for local development."
        );
        std::process::exit(
            if args.first().is_some_and(|v| v == "--help" || v == "-h") {
                0
            } else {
                2
            },
        );
    }
    let database_url = env::var("DATABASE_URL")?;
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&database_url)
        .await?;

    match args[0].as_str() {
        "list" if args.len() == 2 => list_pending(&pool, &args[1]).await?,
        "decide" if args.len() == 4 => {
            let approval_id = Uuid::parse_str(&args[1])?;
            let decision = match args[2].as_str() {
                "approve" => "approved",
                "deny" => "denied",
                _ => return Err("decision must be approve or deny".into()),
            };
            decide(&pool, approval_id, decision, &args[3]).await?;
        }
        _ => return Err("invalid command; use --help".into()),
    }
    Ok(())
}

async fn list_pending(pool: &sqlx::PgPool, actor_email: &str) -> Result<(), Box<dyn Error>> {
    let rows = sqlx::query(
        "SELECT a.id, t.name AS tenant, e.name AS environment, a.reason, \
         p.agent_id, p.task_id, p.customer_id, p.resource_origin, p.pay_to, p.amount_atomic::text AS amount, \
         a.expires_at::text AS expires_at \
         FROM approval_requests a \
         JOIN tenants t ON t.id = a.tenant_id \
         JOIN environments e ON e.tenant_id = a.tenant_id AND e.id = a.environment_id \
         JOIN payment_attempts p ON p.tenant_id = a.tenant_id AND p.id = a.payment_attempt_id \
         JOIN memberships m ON m.tenant_id = a.tenant_id \
         JOIN app_users u ON u.id = m.user_id \
         WHERE u.email = $1 AND m.role IN ('owner', 'admin', 'operator') \
         AND a.status = 'pending' AND a.expires_at > now() ORDER BY a.created_at",
    )
    .bind(actor_email)
    .fetch_all(pool)
    .await?;
    if rows.is_empty() {
        println!("No pending approvals for this operator.");
        return Ok(());
    }
    for row in rows {
        println!(
            "approval={} tenant={} environment={} reason={} amount_atomic={} pay_to={} agent={} task={} customer={} origin={} expires_at={}",
            sqlx::Row::try_get::<Uuid, _>(&row, "id")?,
            sqlx::Row::try_get::<String, _>(&row, "tenant")?,
            sqlx::Row::try_get::<String, _>(&row, "environment")?,
            sqlx::Row::try_get::<String, _>(&row, "reason")?,
            sqlx::Row::try_get::<String, _>(&row, "amount")?,
            sqlx::Row::try_get::<String, _>(&row, "pay_to")?,
            sqlx::Row::try_get::<String, _>(&row, "agent_id")?,
            sqlx::Row::try_get::<Option<String>, _>(&row, "task_id")?.unwrap_or_default(),
            sqlx::Row::try_get::<Option<String>, _>(&row, "customer_id")?.unwrap_or_default(),
            sqlx::Row::try_get::<String, _>(&row, "resource_origin")?,
            sqlx::Row::try_get::<String, _>(&row, "expires_at")?,
        );
    }
    Ok(())
}

async fn decide(
    pool: &sqlx::PgPool,
    approval_id: Uuid,
    decision: &str,
    actor_email: &str,
) -> Result<(), Box<dyn Error>> {
    let mut tx = pool.begin().await?;
    let row = sqlx::query(
        "SELECT tenant_id, environment_id, payment_attempt_id, status, expires_at > now() AS active \
         FROM approval_requests WHERE id = $1 FOR UPDATE",
    )
    .bind(approval_id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or("approval request not found")?;
    let tenant_id: Uuid = sqlx::Row::try_get(&row, "tenant_id")?;
    let environment_id: Uuid = sqlx::Row::try_get(&row, "environment_id")?;
    let payment_attempt_id: Uuid = sqlx::Row::try_get(&row, "payment_attempt_id")?;
    let status: String = sqlx::Row::try_get(&row, "status")?;
    let active: bool = sqlx::Row::try_get(&row, "active")?;
    if status != "pending" || !active {
        return Err("approval is no longer pending".into());
    }

    let actor_id: Uuid = sqlx::query_scalar(
        "SELECT m.user_id FROM memberships m JOIN app_users u ON u.id = m.user_id \
         WHERE m.tenant_id = $1 AND u.email = $2 AND m.role IN ('owner', 'admin', 'operator')",
    )
    .bind(tenant_id)
    .bind(actor_email)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or("operator is not authorized for this tenant")?;

    sqlx::query(
        "UPDATE approval_requests SET status = $1, decided_by = $2, decided_at = now() \
         WHERE tenant_id = $3 AND id = $4 AND status = 'pending'",
    )
    .bind(decision)
    .bind(actor_id)
    .bind(tenant_id)
    .bind(approval_id)
    .execute(&mut *tx)
    .await?;
    if decision == "denied" {
        sqlx::query(
            "UPDATE payment_attempts SET decision = 'deny', status = 'blocked', updated_at = now() \
             WHERE tenant_id = $1 AND id = $2 AND decision = 'approval'",
        )
        .bind(tenant_id)
        .bind(payment_attempt_id)
        .execute(&mut *tx)
        .await?;
    }
    let action = format!("approval.{decision}");
    sqlx::query(
        "INSERT INTO audit_events (tenant_id, id, actor_user_id, action, object_type, object_id, metadata) \
         VALUES ($1, $2, $3, $4, 'approval_request', $5, $6)",
    )
    .bind(tenant_id)
    .bind(Uuid::new_v4())
    .bind(actor_id)
    .bind(action)
    .bind(approval_id.to_string())
    .bind(serde_json::json!({ "environment_id": environment_id, "payment_attempt_id": payment_attempt_id }))
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    println!(
        "Approval {approval_id} {decision}. The gateway must retry the exact same reservation request."
    );
    Ok(())
}
