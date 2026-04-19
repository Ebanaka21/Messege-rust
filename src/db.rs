use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::PgPool;

use crate::config::Config;

pub async fn create_pool(config: &Config) -> Result<PgPool, sqlx::Error> {
    let options = PgConnectOptions::new()
        .host(&config.db_host)
        .port(config.db_port)
        .username(&config.db_user)
        .password(&config.db_pass)
        .database(&config.db_name);

    tracing::info!(
        "Connecting to PostgreSQL: {}:{}/{}",
        config.db_host,
        config.db_port,
        config.db_name
    );

    let pool = PgPoolOptions::new()
        .max_connections(10)
        .connect_with(options)
        .await?;

    tracing::info!("Connected to PostgreSQL");

    // Verify connection
    let (current_db,): (String,) = sqlx::query_as("SELECT current_database()")
        .fetch_one(&pool)
        .await?;
    tracing::info!("Current database: {}", current_db);

    // Run migrations (non-fatal — Go Gateway AutoMigrate creates most tables)
    run_migrations(&pool).await;

    Ok(pool)
}

async fn run_migrations(pool: &PgPool) {
    // Create call_history table if not exists
    match sqlx::query(
        r#"
        CREATE TABLE IF NOT EXISTS call_history (
            id SERIAL PRIMARY KEY,
            conversation_id INT NOT NULL,
            caller_id INT NOT NULL,
            callee_id INT NOT NULL,
            status VARCHAR(20) NOT NULL DEFAULT 'ringing',
            sdp_offer TEXT,
            sdp_answer TEXT,
            started_at TIMESTAMPTZ,
            answered_at TIMESTAMPTZ,
            ended_at TIMESTAMPTZ,
            duration_ms INT,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        )
        "#,
    )
    .execute(pool)
    .await
    {
        Ok(_) => tracing::info!("call_history table ready"),
        Err(e) => tracing::warn!("Could not create call_history: {}", e),
    }

    // Add voice columns to messages if not exist
    if let Err(e) = sqlx::query("ALTER TABLE messages ADD COLUMN IF NOT EXISTS voice_duration INT")
        .execute(pool)
        .await
    {
        tracing::warn!("Could not add voice_duration column: {}", e);
    }

    if let Err(e) =
        sqlx::query("ALTER TABLE messages ADD COLUMN IF NOT EXISTS voice_waveform JSONB")
            .execute(pool)
            .await
    {
        tracing::warn!("Could not add voice_waveform column: {}", e);
    }

    // Widen the messages.type constraint to include 'voice' and 'call' if it exists.
    // We do this by dropping the old constraint (if any) and adding a broader one.
    // Safe to run repeatedly — IF NOT EXISTS / DO NOTHING patterns handle idempotency.
    let _ = sqlx::query(
        r#"
        DO $$
        BEGIN
            -- Drop the old restrictive constraint if it exists
            IF EXISTS (
                SELECT 1 FROM pg_constraint
                WHERE conname = 'messages_type_check'
                  AND conrelid = 'messages'::regclass
            ) THEN
                ALTER TABLE messages DROP CONSTRAINT messages_type_check;
                ALTER TABLE messages
                    ADD CONSTRAINT messages_type_check
                    CHECK (type IN ('text', 'image', 'file', 'voice', 'call', 'forward', 'pin'));
            END IF;
        END
        $$
        "#,
    )
    .execute(pool)
    .await;

    tracing::info!("Database migrations check complete");
}
