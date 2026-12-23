use std::{env, error::Error};

use sha2::{Digest, Sha256};
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    if args.len() != 4
        || args
            .first()
            .is_some_and(|arg| arg == "--help" || arg == "-h")
    {
        eprintln!(
            "usage: credential-admin rotate <tenant-name> <environment-name> <owner-or-admin-email>"
        );
        eprintln!(
            "DATABASE_URL must point to an operator/admin connection. The replacement token is printed once."
        );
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
    if args[0] != "rotate" {
        return Err("command must be rotate".into());
    }
    let operator_email = args[3].trim().to_lowercase();
    if operator_email.is_empty() || operator_email.len() > 320 {
        return Err("invalid operator email".into());
    }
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
    .bind(&args[1])
    .bind(&args[2])
    .bind(&operator_email)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or("tenant, environment, or owner/admin membership not found")?;
    let tenant_id: Uuid = sqlx::Row::try_get(&row, "tenant_id")?;
    let environment_id: Uuid = sqlx::Row::try_get(&row, "environment_id")?;
    let operator_id: Uuid = sqlx::Row::try_get(&row, "operator_id")?;

    sqlx::query(
        "UPDATE gateway_credentials SET revoked_at = now() \
         WHERE tenant_id = $1 AND environment_id = $2 AND revoked_at IS NULL",
    )
    .bind(tenant_id)
    .bind(environment_id)
    .execute(&mut *tx)
    .await?;

    let token = format!(
        "xg_dev_{}{}",
        Uuid::new_v4().simple(),
        Uuid::new_v4().simple()
    );
    let token_hash = Sha256::digest(token.as_bytes()).to_vec();
    sqlx::query(
        "INSERT INTO gateway_credentials (id, tenant_id, environment_id, token_hash, label) \
         VALUES ($1, $2, $3, $4, 'operator-rotated')",
    )
    .bind(Uuid::new_v4())
    .bind(tenant_id)
    .bind(environment_id)
    .bind(token_hash)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO audit_events (tenant_id, id, actor_user_id, action, object_type, object_id, metadata) \
         VALUES ($1, $2, $3, 'gateway_credential.rotated', 'environment', $4, '{}'::jsonb)",
    )
    .bind(tenant_id)
    .bind(Uuid::new_v4())
    .bind(operator_id)
    .bind(environment_id.to_string())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    println!("GATEWAY_TOKEN={token}");
    Ok(())
}
