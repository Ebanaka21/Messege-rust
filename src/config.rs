use std::env;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceProcessingProfile {
    Soft,
    Balanced,
    Aggressive,
    Auto,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub port: u16,
    pub db_host: String,
    pub db_port: u16,
    pub db_user: String,
    pub db_pass: String,
    pub db_name: String,
    pub socket_server_url: String,
    pub upload_dir: String,
    pub auth_service_url: String,
    pub client_token: String,
    pub jwt_secret: String,
    pub voice_processing_enabled: bool,
    pub ffmpeg_bin: String,
    pub voice_target_bitrate_k: u32,
    pub voice_target_sample_rate: u32,
    pub voice_trim_silence: bool,
    pub voice_highpass_hz: u32,
    pub voice_lowpass_hz: u32,
    pub voice_target_lufs: i32,
    pub voice_denoise_enabled: bool,
    pub voice_denoise_amount_db: i32,
    pub voice_compressor_enabled: bool,
    pub voice_rnnoise_enabled: bool,
    pub voice_rnnoise_model_path: String,
    pub voice_profile: VoiceProcessingProfile,
    pub voice_auto_regulation: bool,
    pub voice_expander_enabled: bool,
    pub voice_expander_threshold: f64,
    pub voice_expander_ratio: f64,
    pub voice_expander_range: f64,
    pub voice_expander_attack_ms: u32,
    pub voice_expander_release_ms: u32,
    pub voice_post_denoise_enabled: bool,
    pub voice_post_denoise_nr: i32,
    pub voice_post_denoise_nf: i32,
    pub voice_max_filter_aggression: f64,
    // Smart engine: 2-pass adaptive processing (analyse → decide → process)
    pub voice_smart_engine_enabled: bool,
    pub voice_smart_noise_threshold_db: f64,
    pub voice_smart_silence_threshold_pct: f64,
    pub voice_smart_lra_threshold_lu: f64,
    pub voice_mains_hum_hz: u32,
    pub voice_multiband_enabled: bool,
    pub voice_max_concurrent: usize,
    pub voice_overload_timeout_ms: u64,
    // Real-time call audio quality settings (served to frontend via /api/calls/config)
    pub call_bitrate_kbps: u32,
    pub call_enable_fec: bool,
    pub call_enable_dtx: bool,
    pub call_ptime_ms: u32,
    pub expo_push_enabled: bool,
    pub expo_push_endpoint: String,
    pub mobile_push_context_ttl_sec: u64,
    /// Base URL used to build public voice file URLs (e.g. "https://api.example.com").
    /// Defaults to http://localhost:8090 for local dev.
    pub voice_base_url: String,
    /// Shared secret for internal /api/notify calls to go-socket-server.
    /// Must match NOTIFY_SECRET env var on the socket server.
    /// Empty string means no auth header is sent (works when socket server has no secret set).
    pub notify_secret: String,
}

impl Config {
    pub fn from_env() -> Self {
        Self {
            port: env::var("PORT")
                .unwrap_or_else(|_| "8090".into())
                .parse()
                .unwrap_or(8090),
            db_host: env::var("DB_HOST").unwrap_or_else(|_| "127.0.0.1".into()),
            db_port: env::var("DB_PORT")
                .unwrap_or_else(|_| "5432".into())
                .parse()
                .unwrap_or(5432),
            db_user: env::var("DB_USERNAME").unwrap_or_else(|_| "nexory_gateway".into()),
            db_pass: env::var("DB_PASSWORD").unwrap_or_else(|_| String::new()),
            db_name: env::var("DB_DATABASE").unwrap_or_else(|_| "nexory_gateway".into()),
            socket_server_url: env::var("SOCKET_SERVER_URL")
                .unwrap_or_else(|_| "http://localhost:8080".into()),
            upload_dir: env::var("UPLOAD_DIR").unwrap_or_else(|_| "./uploads/voices".into()),
            auth_service_url: env::var("AUTH_SERVICE_URL")
                .unwrap_or_else(|_| "http://127.0.0.1:8000".into()),
            client_token: env::var("CLIENT_TOKEN")
                .unwrap_or_else(|_| "secure-gateway-token-2025".into()),
            jwt_secret: env::var("JWT_SECRET").unwrap_or_default(),
            voice_processing_enabled: env::var("VOICE_PROCESSING_ENABLED")
                .map(|v| parse_bool(&v))
                .unwrap_or(true),
            ffmpeg_bin: env::var("FFMPEG_BIN").unwrap_or_else(|_| "ffmpeg".into()),
            voice_target_bitrate_k: env::var("VOICE_TARGET_BITRATE_K")
                .unwrap_or_else(|_| "24".into())
                .parse()
                .unwrap_or(24),
            voice_target_sample_rate: env::var("VOICE_TARGET_SAMPLE_RATE")
                .unwrap_or_else(|_| "24000".into())
                .parse()
                .unwrap_or(24000),
            voice_trim_silence: env::var("VOICE_TRIM_SILENCE")
                .map(|v| parse_bool(&v))
                .unwrap_or(false),
            voice_highpass_hz: env::var("VOICE_HIGHPASS_HZ")
                .unwrap_or_else(|_| "80".into())
                .parse()
                .unwrap_or(80)
                .clamp(40, 250),
            voice_lowpass_hz: env::var("VOICE_LOWPASS_HZ")
                .unwrap_or_else(|_| "7800".into())
                .parse()
                .unwrap_or(7800)
                .clamp(2500, 12000),
            voice_target_lufs: env::var("VOICE_TARGET_LUFS")
                .unwrap_or_else(|_| "-16".into())
                .parse()
                .unwrap_or(-16)
                .clamp(-24, -10),
            voice_denoise_enabled: env::var("VOICE_DENOISE_ENABLED")
                .map(|v| parse_bool(&v))
                .unwrap_or(true),
            voice_denoise_amount_db: env::var("VOICE_DENOISE_AMOUNT_DB")
                .unwrap_or_else(|_| "12".into())
                .parse()
                .unwrap_or(12)
                .clamp(0, 40),
            voice_compressor_enabled: env::var("VOICE_COMPRESSOR_ENABLED")
                .map(|v| parse_bool(&v))
                .unwrap_or(true),
            voice_rnnoise_enabled: env::var("VOICE_RNNOISE_ENABLED")
                .map(|v| parse_bool(&v))
                .unwrap_or(true),
            voice_rnnoise_model_path: env::var("VOICE_RNNOISE_MODEL_PATH").unwrap_or_default(),
            voice_profile: parse_voice_profile(
                &env::var("VOICE_PROFILE").unwrap_or_else(|_| "auto".into()),
            ),
            voice_auto_regulation: env::var("VOICE_AUTO_REGULATION")
                .map(|v| parse_bool(&v))
                .unwrap_or(true),
            voice_expander_enabled: env::var("VOICE_EXPANDER_ENABLED")
                .map(|v| parse_bool(&v))
                .unwrap_or(true),
            voice_expander_threshold: env::var("VOICE_EXPANDER_THRESHOLD")
                .unwrap_or_else(|_| "0.022".into())
                .parse::<f64>()
                .unwrap_or(0.022)
                .clamp(0.005, 0.2),
            voice_expander_ratio: env::var("VOICE_EXPANDER_RATIO")
                .unwrap_or_else(|_| "2.0".into())
                .parse::<f64>()
                .unwrap_or(2.0)
                .clamp(1.1, 8.0),
            voice_expander_range: env::var("VOICE_EXPANDER_RANGE")
                .unwrap_or_else(|_| "0.22".into())
                .parse::<f64>()
                .unwrap_or(0.22)
                .clamp(0.05, 1.0),
            voice_expander_attack_ms: env::var("VOICE_EXPANDER_ATTACK_MS")
                .unwrap_or_else(|_| "12".into())
                .parse()
                .unwrap_or(12)
                .clamp(1, 1000),
            voice_expander_release_ms: env::var("VOICE_EXPANDER_RELEASE_MS")
                .unwrap_or_else(|_| "220".into())
                .parse()
                .unwrap_or(220)
                .clamp(10, 3000),
            voice_post_denoise_enabled: env::var("VOICE_POST_DENOISE_ENABLED")
                .map(|v| parse_bool(&v))
                .unwrap_or(true),
            voice_post_denoise_nr: env::var("VOICE_POST_DENOISE_NR")
                .unwrap_or_else(|_| "6".into())
                .parse()
                .unwrap_or(6)
                .clamp(0, 20),
            voice_post_denoise_nf: env::var("VOICE_POST_DENOISE_NF")
                .unwrap_or_else(|_| "-38".into())
                .parse()
                .unwrap_or(-38)
                .clamp(-80, -20),
            voice_max_filter_aggression: env::var("VOICE_MAX_FILTER_AGGRESSION")
                .unwrap_or_else(|_| "0.82".into())
                .parse::<f64>()
                .unwrap_or(0.82)
                .clamp(0.45, 1.0),
            voice_smart_engine_enabled: env::var("VOICE_SMART_ENGINE")
                .map(|v| parse_bool(&v))
                .unwrap_or(false),
            voice_smart_noise_threshold_db: env::var("VOICE_SMART_NOISE_THRESHOLD_DB")
                .unwrap_or_else(|_| "-48".into())
                .parse()
                .unwrap_or(-48.0),
            voice_smart_silence_threshold_pct: env::var("VOICE_SMART_SILENCE_THRESHOLD_PCT")
                .unwrap_or_else(|_| "0.15".into())
                .parse()
                .unwrap_or(0.15),
            voice_smart_lra_threshold_lu: env::var("VOICE_SMART_LRA_THRESHOLD_LU")
                .unwrap_or_else(|_| "10".into())
                .parse()
                .unwrap_or(10.0),
            voice_mains_hum_hz: {
                let v = env::var("VOICE_MAINS_HUM_HZ")
                    .unwrap_or_else(|_| "50".into())
                    .parse()
                    .unwrap_or(50u32);
                if v == 60 {
                    60
                } else {
                    50
                }
            },
            voice_multiband_enabled: env::var("VOICE_MULTIBAND_ENABLED")
                .map(|v| parse_bool(&v))
                .unwrap_or(false),
            voice_max_concurrent: env::var("VOICE_MAX_CONCURRENT")
                .unwrap_or_else(|_| "4".into())
                .parse()
                .unwrap_or(4)
                .max(1),
            voice_overload_timeout_ms: env::var("VOICE_OVERLOAD_TIMEOUT_MS")
                .unwrap_or_else(|_| "2000".into())
                .parse()
                .unwrap_or(2000),
            call_bitrate_kbps: env::var("CALL_BITRATE_KBPS")
                .unwrap_or_else(|_| "64".into())
                .parse()
                .unwrap_or(64)
                .clamp(24, 128),
            call_enable_fec: env::var("CALL_ENABLE_FEC")
                .map(|v| parse_bool(&v))
                .unwrap_or(true),
            call_enable_dtx: env::var("CALL_ENABLE_DTX")
                .map(|v| parse_bool(&v))
                .unwrap_or(true),
            call_ptime_ms: env::var("CALL_PTIME_MS")
                .unwrap_or_else(|_| "20".into())
                .parse()
                .unwrap_or(20)
                .clamp(10, 60),
            expo_push_enabled: env::var("EXPO_PUSH_ENABLED")
                .map(|v| parse_bool(&v))
                .unwrap_or(true),
            expo_push_endpoint: env::var("EXPO_PUSH_ENDPOINT")
                .unwrap_or_else(|_| "https://exp.host/--/api/v2/push/send".into()),
            mobile_push_context_ttl_sec: env::var("MOBILE_PUSH_CONTEXT_TTL_SEC")
                .unwrap_or_else(|_| "120".into())
                .parse()
                .unwrap_or(120)
                .max(1),
            voice_base_url: env::var("VOICE_BASE_URL")
                .unwrap_or_else(|_| "http://localhost:8090".into())
                .trim_end_matches('/')
                .to_string(),
            notify_secret: env::var("NOTIFY_SECRET").unwrap_or_default(),
        }
    }
}

fn parse_bool(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "on"
    )
}

fn parse_voice_profile(value: &str) -> VoiceProcessingProfile {
    match value.trim().to_ascii_lowercase().as_str() {
        "soft" => VoiceProcessingProfile::Soft,
        "balanced" => VoiceProcessingProfile::Balanced,
        "aggressive" => VoiceProcessingProfile::Aggressive,
        "auto" => VoiceProcessingProfile::Auto,
        _ => VoiceProcessingProfile::Auto,
    }
}

#[cfg(test)]
mod tests {
    use super::{parse_voice_profile, VoiceProcessingProfile};

    #[test]
    fn parse_voice_profile_supported_values() {
        assert_eq!(parse_voice_profile("soft"), VoiceProcessingProfile::Soft);
        assert_eq!(
            parse_voice_profile("balanced"),
            VoiceProcessingProfile::Balanced
        );
        assert_eq!(
            parse_voice_profile("aggressive"),
            VoiceProcessingProfile::Aggressive
        );
        assert_eq!(parse_voice_profile("auto"), VoiceProcessingProfile::Auto);
    }

    #[test]
    fn parse_voice_profile_fallback_to_auto() {
        assert_eq!(
            parse_voice_profile("unknown-profile"),
            VoiceProcessingProfile::Auto
        );
    }
}
