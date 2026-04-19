mod app;
mod auth;
mod config;
mod db;
mod models;
mod routes;
mod services;

use sqlx::PgPool;
use tracing_subscriber::EnvFilter;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub config: config::Config,
}

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();

    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env().add_directive("info".parse().unwrap()))
        .init();

    let config = config::Config::from_env();
    if config.jwt_secret.trim().is_empty() {
        panic!("JWT_SECRET is not configured for rust-voice-engine");
    }

    tracing::info!("Starting Rust Voice Engine on port {}", config.port);
    tracing::info!(
        "Voice processing config: enabled={}, profile={:?}, auto_regulation={}, smart_engine={}, ffmpeg_bin={}, bitrate={}k, sample_rate={}Hz, trim_silence={}, hp={}Hz, lp={}Hz, lufs={}, denoise={} ({}dB), compressor={}, rnnoise_enabled={}, rnnoise_model={}",
        config.voice_processing_enabled,
        config.voice_profile,
        config.voice_auto_regulation,
        config.voice_smart_engine_enabled,
        config.ffmpeg_bin,
        config.voice_target_bitrate_k,
        config.voice_target_sample_rate,
        config.voice_trim_silence,
        config.voice_highpass_hz,
        config.voice_lowpass_hz,
        config.voice_target_lufs,
        config.voice_denoise_enabled,
        config.voice_denoise_amount_db,
        config.voice_compressor_enabled,
        config.voice_rnnoise_enabled,
        if config.voice_rnnoise_model_path.trim().is_empty() {
            "<not set>"
        } else {
            "<set>"
        }
    );
    tracing::info!(
        "Performance config: max_concurrent={}, overload_timeout={}ms, mains_hum={}Hz, multiband={}, expander_enabled={}, expander(thr={:.3},ratio={:.2},range={:.2},a={}ms,r={}ms), post_denoise={} (nr={}, nf={}), aggression_cap={:.2}",
        config.voice_max_concurrent,
        config.voice_overload_timeout_ms,
        config.voice_mains_hum_hz,
        config.voice_multiband_enabled,
        config.voice_expander_enabled,
        config.voice_expander_threshold,
        config.voice_expander_ratio,
        config.voice_expander_range,
        config.voice_expander_attack_ms,
        config.voice_expander_release_ms,
        config.voice_post_denoise_enabled,
        config.voice_post_denoise_nr,
        config.voice_post_denoise_nf,
        config.voice_max_filter_aggression,
    );

    let pool = db::create_pool(&config)
        .await
        .expect("Failed to connect to database");

    let state = AppState {
        pool,
        config: config.clone(),
    };

    let app = app::build_router(state);

    let addr = format!("0.0.0.0:{}", config.port);
    tracing::info!("Listening on {}", addr);

    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("Failed to bind");

    axum::serve(listener, app).await.expect("Server error");
}
