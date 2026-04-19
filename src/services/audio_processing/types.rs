use crate::config::Config;

pub struct PreparedVoice {
    pub bytes: Vec<u8>,
    pub extension: String,
    pub mime: String,
    pub processed: bool,
}

pub(super) struct AudioAnalysis {
    pub(super) rms_level_db: f64,
    pub(super) peak_level_db: f64,
    pub(super) noise_floor_db: f64,
    pub(super) dynamic_range_db: f64,
    pub(super) crest_factor_db: f64,
    pub(super) dc_offset: f64,
    pub(super) flat_factor: f64,
    pub(super) num_samples: u64,
    pub(super) num_nans: u64,
    pub(super) num_infs: u64,
    pub(super) num_channels: u32,
    pub(super) total_silence_sec: f64,
    pub(super) integrated_loudness: f64,
    pub(super) loudness_range: f64,
    pub(super) duration_sec: f64,
    pub(super) silence_ratio: f64,
    pub(super) estimated_snr_db: f64,
}

impl Default for AudioAnalysis {
    fn default() -> Self {
        Self {
            rms_level_db: -20.0,
            peak_level_db: -6.0,
            noise_floor_db: -60.0,
            dynamic_range_db: 54.0,
            crest_factor_db: 14.0,
            dc_offset: 0.0,
            flat_factor: 0.0,
            num_samples: 0,
            num_nans: 0,
            num_infs: 0,
            num_channels: 1,
            total_silence_sec: 0.0,
            integrated_loudness: -16.0,
            loudness_range: 8.0,
            duration_sec: 0.0,
            silence_ratio: 0.0,
            estimated_snr_db: 40.0,
        }
    }
}

pub(super) struct ProcessingDecisions {
    // Error correction (applied first)
    pub(super) apply_dc_fix: bool,
    pub(super) dc_shift: f64,
    pub(super) apply_declip: bool,
    pub(super) apply_declick: bool,

    // Mains hum removal (50/60 Hz notch + harmonics)
    pub(super) apply_mains_notch: bool,
    pub(super) mains_freq: u32,

    // Stereo-to-mono with phase correction
    pub(super) apply_phase_correction: bool,
    pub(super) is_stereo_input: bool,

    // Frequency filtering
    pub(super) highpass_hz: u32,
    pub(super) lowpass_hz: u32,

    // Noise reduction
    pub(super) apply_denoise: bool,
    pub(super) denoise_strength_db: i32,
    pub(super) prefer_rnnoise: bool,

    // Downward expander (reduces residual background between phrases)
    pub(super) apply_expander: bool,
    pub(super) expander_threshold: f64,
    pub(super) expander_ratio: f64,
    pub(super) expander_range: f64,
    pub(super) expander_attack_ms: u32,
    pub(super) expander_release_ms: u32,

    // Light residual cleanup after neural denoise.
    pub(super) apply_post_denoise_cleanup: bool,
    pub(super) post_denoise_nr: i32,
    pub(super) post_denoise_nf: i32,

    // Silence trimming
    pub(super) apply_silence_trim: bool,
    pub(super) silence_threshold_db: i32,

    // De-essing (sibilance control)
    pub(super) apply_deess: bool,
    pub(super) deess_frequency: u32,
    pub(super) deess_intensity: f64,

    // Warmth EQ (low-mid body for thin recordings)
    pub(super) apply_warmth_eq: bool,
    pub(super) warmth_gain_db: f64,

    // Presence / clarity EQ boost (compensates denoise dulling)
    pub(super) apply_presence_boost: bool,
    pub(super) presence_freq: u32,
    pub(super) presence_gain_db: f64,

    // Dynamic range compression
    pub(super) apply_compressor: bool,
    pub(super) use_multiband: bool,
    pub(super) compressor_threshold_db: i32,
    pub(super) compressor_ratio: f64,
    pub(super) compressor_makeup_db: f64,

    // Loudness normalization
    pub(super) target_lufs: i32,
    pub(super) target_lra: f64,

    // Adaptive encoding
    pub(super) adaptive_bitrate_k: Option<u32>,
    pub(super) adaptive_sample_rate: Option<u32>,

    pub(super) reasoning: Vec<String>,
}

impl ProcessingDecisions {
    pub(super) fn default_from_config(config: &Config) -> Self {
        Self {
            apply_dc_fix: false,
            dc_shift: 0.0,
            apply_declip: false,
            apply_declick: false,
            apply_mains_notch: false,
            mains_freq: 50,
            apply_phase_correction: false,
            is_stereo_input: false,
            highpass_hz: config.voice_highpass_hz,
            lowpass_hz: config.voice_lowpass_hz,
            apply_denoise: config.voice_denoise_enabled,
            denoise_strength_db: config.voice_denoise_amount_db,
            prefer_rnnoise: config.voice_rnnoise_enabled,
            apply_expander: config.voice_expander_enabled,
            expander_threshold: config.voice_expander_threshold,
            expander_ratio: config.voice_expander_ratio,
            expander_range: config.voice_expander_range,
            expander_attack_ms: config.voice_expander_attack_ms,
            expander_release_ms: config.voice_expander_release_ms,
            apply_post_denoise_cleanup: config.voice_post_denoise_enabled,
            post_denoise_nr: config.voice_post_denoise_nr,
            post_denoise_nf: config.voice_post_denoise_nf,
            apply_silence_trim: config.voice_trim_silence,
            silence_threshold_db: -48,
            apply_deess: false,
            deess_frequency: 5500,
            deess_intensity: 0.4,
            apply_warmth_eq: false,
            warmth_gain_db: 0.0,
            apply_presence_boost: false,
            presence_freq: 3200,
            presence_gain_db: 0.0,
            apply_compressor: config.voice_compressor_enabled,
            use_multiband: false,
            compressor_threshold_db: -22,
            compressor_ratio: 2.2,
            compressor_makeup_db: 2.0,
            target_lufs: config.voice_target_lufs,
            target_lra: 9.0,
            adaptive_bitrate_k: None,
            adaptive_sample_rate: None,
            reasoning: Vec::new(),
        }
    }
}
