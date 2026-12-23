use std::{env, error::Error, fs};

use serde::{Deserialize, Serialize};
use sqlx::{postgres::PgPoolOptions, types::Json};
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
struct PolicyInput {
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

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.len() != 5
        || args
            .first()
            .is_some_and(|arg| arg == "--help" || arg == "-h")
    {
        eprintln!(
            "usage: policy-admin set <tenant-name> <environment-name> <owner-or-admin-email> <policy.json>"
        );
        eprintln!("DATABASE_URL must be an operator/admin database connection.");
        std::process::exit(
            if args
                .first()
                .is_some_and(|arg| arg == "--help" || arg == "-h")
            {
                0
            } else {
                2
            },
        );
    }
    if args[0] != "set" {
        return Err("command must be set".into());
    }
    let tenant_name = &args[1];
    let environment_name = &args[2];
    let operator_email = args[3].trim().to_lowercase();
    let policy: PolicyInput = serde_json::from_str(&fs::read_to_string(&args[4])?)?;
    validate_policy(&policy)?;
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&env::var("DATABASE_URL")?)
        .await?;
    let mut tx = pool.begin().await?;
    let row = sqlx::query(
        "SELECT t.id AS tenant_id, e.id AS environment_id, m.user_id AS operator_id \
         FROM tenants t JOIN environments e ON e.tenant_id = t.id \
         JOIN memberships m ON m.tenant_id = t.id JOIN app_users u ON u.id = m.user_id \
         WHERE t.name = $1 AND e.name = $2 AND lower(u.email) = $3 AND m.role IN ('owner', 'admin') \
         FOR UPDATE OF t, e",
    )
    .bind(tenant_name)
    .bind(environment_name)
    .bind(&operator_email)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or("tenant, environment, or owner/admin membership not found")?;
    let tenant_id: Uuid = sqlx::Row::try_get(&row, "tenant_id")?;
    let environment_id: Uuid = sqlx::Row::try_get(&row, "environment_id")?;
    let operator_id: Uuid = sqlx::Row::try_get(&row, "operator_id")?;
    let version: i64 = sqlx::query_scalar(
        "SELECT COALESCE(MAX(version), 0) + 1 FROM policies WHERE tenant_id = $1 AND environment_id = $2",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO policies (tenant_id, environment_id, version, document, created_by) \
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .bind(version)
    .bind(Json(&policy))
    .bind(operator_id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO audit_events (tenant_id, id, actor_user_id, action, object_type, object_id, metadata) \
         VALUES ($1, $2, $3, 'policy.updated', 'environment', $4, jsonb_build_object('policy_version', $5))",
    )
    .bind(tenant_id)
    .bind(Uuid::new_v4())
    .bind(operator_id)
    .bind(environment_id.to_string())
    .bind(version)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    println!("Saved tenant policy version {version} for {tenant_name}/{environment_name}.");
    Ok(())
}

fn validate_policy(policy: &PolicyInput) -> Result<(), Box<dyn Error>> {
    if policy.allowed_schemes.is_empty()
        || policy.allowed_networks.is_empty()
        || policy.allowed_assets.is_empty()
        || policy.allowed_recipients.is_empty()
    {
        return Err("policy allowlists must each contain at least one value".into());
    }
    if policy.max_per_payment_atomic == 0
        || policy.max_hourly_atomic == 0
        || policy.max_daily_atomic == 0
        || policy.max_endpoint_attempts == 0
    {
        return Err("policy limits must be greater than zero".into());
    }
    if policy
        .allowed_schemes
        .iter()
        .chain(&policy.allowed_networks)
        .chain(&policy.allowed_assets)
        .chain(&policy.allowed_recipients)
        .any(|value| value.trim().is_empty())
    {
        return Err("policy allowlists cannot contain empty values".into());
    }
    Ok(())
}
