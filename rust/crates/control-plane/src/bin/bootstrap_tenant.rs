use std::{env, error::Error, fs};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::{postgres::PgPoolOptions, types::Json};
use uuid::Uuid;

#[derive(Debug, Deserialize, Serialize)]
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
    if args.len() != 4 || args[0] == "--help" || args[0] == "-h" {
        eprintln!(
            "usage: bootstrap-tenant <tenant-name> <owner-email> <environment-name> <policy.json>"
        );
        eprintln!(
            "DATABASE_URL must point to an operator/admin database connection for this one-time setup."
        );
        std::process::exit(
            if args.first().is_some_and(|v| v == "--help" || v == "-h") {
                0
            } else {
                2
            },
        );
    }
    let tenant_name = &args[0];
    let owner_email = &args[1];
    let environment_name = &args[2];
    let policy_text = fs::read_to_string(&args[3])?;
    let policy: PolicyInput = serde_json::from_str(&policy_text)?;
    validate_policy(&policy)?;

    let database_url = env::var("DATABASE_URL")?;
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&database_url)
        .await?;
    let mut tx = pool.begin().await?;

    let tenant_id = Uuid::new_v4();
    sqlx::query("INSERT INTO tenants (id, name) VALUES ($1, $2)")
        .bind(tenant_id)
        .bind(tenant_name)
        .execute(&mut *tx)
        .await?;

    let proposed_user_id = Uuid::new_v4();
    sqlx::query("INSERT INTO app_users (id, email) VALUES ($1, $2) ON CONFLICT (email) DO NOTHING")
        .bind(proposed_user_id)
        .bind(owner_email)
        .execute(&mut *tx)
        .await?;
    let owner_id: Uuid = sqlx::query_scalar("SELECT id FROM app_users WHERE email = $1")
        .bind(owner_email)
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO memberships (tenant_id, user_id, role) VALUES ($1, $2, 'owner') \
         ON CONFLICT (tenant_id, user_id) DO UPDATE SET role = 'owner'",
    )
    .bind(tenant_id)
    .bind(owner_id)
    .execute(&mut *tx)
    .await?;

    let environment_id = Uuid::new_v4();
    sqlx::query("INSERT INTO environments (id, tenant_id, name) VALUES ($1, $2, $3)")
        .bind(environment_id)
        .bind(tenant_id)
        .bind(environment_name)
        .execute(&mut *tx)
        .await?;

    let policy_version: i64 = 1;
    sqlx::query(
        "INSERT INTO policies (tenant_id, environment_id, version, document, created_by) \
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .bind(policy_version)
    .bind(Json(&policy))
    .bind(owner_id)
    .execute(&mut *tx)
    .await?;

    // Two independent UUIDv4 values provide 244 random bits. The raw token is
    // printed once; only its SHA-256 hash is stored in PostgreSQL.
    let gateway_token = format!(
        "xg_dev_{}{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    );
    let token_hash = Sha256::digest(gateway_token.as_bytes()).to_vec();
    sqlx::query(
        "INSERT INTO gateway_credentials \
         (id, tenant_id, environment_id, token_hash, label) \
         VALUES ($1, $2, $3, $4, 'bootstrap-tenant')",
    )
    .bind(Uuid::new_v4())
    .bind(tenant_id)
    .bind(environment_id)
    .bind(token_hash)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    println!("Tenant: {tenant_name} ({tenant_id})");
    println!("Environment: {environment_name} ({environment_id})");
    println!("Gateway credential (shown once; save it securely): {gateway_token}");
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
        .any(|value| value.trim().is_empty())
        || policy
            .allowed_networks
            .iter()
            .any(|value| value.trim().is_empty())
        || policy
            .allowed_assets
            .iter()
            .any(|value| value.trim().is_empty())
        || policy
            .allowed_recipients
            .iter()
            .any(|value| value.trim().is_empty())
    {
        return Err("policy allowlists cannot contain empty values".into());
    }
    Ok(())
}
