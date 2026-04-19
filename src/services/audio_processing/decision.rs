use crate::config::{Config, VoiceProcessingProfile};

use super::types::{AudioAnalysis, ProcessingDecisions};

pub(super) fn decide_processing(analysis: &AudioAnalysis, config: &Config) -> ProcessingDecisions {
    let mut d = ProcessingDecisions::default_from_config(config);
    apply_profile_defaults(&mut d, config);

    let noise_thresh = config.voice_smart_noise_threshold_db;
    let silence_thresh = config.voice_smart_silence_threshold_pct;
    let lra_thresh = config.voice_smart_lra_threshold_lu;

    // Error correction (applied first in chain)
    if analysis.dc_offset.abs() > 0.01 {
        d.apply_dc_fix = true;
        d.dc_shift = -analysis.dc_offset;
        d.reasoning.push(format!(
            "DC offset {:.4} detected -> dcshift={:.4}",
            analysis.dc_offset, d.dc_shift
        ));
    } else {
        d.reasoning.push(format!(
            "DC offset minimal ({:.4}) -> skip dcshift",
            analysis.dc_offset
        ));
    }

    // Clipping / click cleanup
    let is_clipped = analysis.peak_level_db > -0.3 && analysis.flat_factor > 2.0;
    let is_heavily_clipped = analysis.peak_level_db > -0.1 && analysis.crest_factor_db < 4.0;
    if is_clipped || is_heavily_clipped {
        d.apply_declip = true;
        d.reasoning.push(format!(
            "Clipping detected (peak={:.1}dB, flat={:.1}, crest={:.1}) -> adeclip",
            analysis.peak_level_db, analysis.flat_factor, analysis.crest_factor_db
        ));
    } else {
        d.reasoning.push(format!(
            "No clipping (peak={:.1}dB, flat={:.1}) -> skip declip",
            analysis.peak_level_db, analysis.flat_factor
        ));
    }

    let has_corrupted_samples = analysis.num_nans > 0 || analysis.num_infs > 0;
    if has_corrupted_samples || d.apply_declip {
        d.apply_declick = true;
        if has_corrupted_samples {
            d.reasoning.push(format!(
                "Corrupted samples (NaN={}, Inf={}) -> adeclick",
                analysis.num_nans, analysis.num_infs
            ));
        } else {
            d.reasoning
                .push("Clipped audio -> adeclick for click/pop cleanup".into());
        }
    } else {
        d.reasoning
            .push("No clicks detected -> skip declick".into());
    }

    // Mains hum detection (50/60 Hz)
    let hum_likely = analysis.dc_offset.abs() > 0.005
        && analysis.noise_floor_db > -50.0
        && analysis.noise_floor_db < -20.0
        && analysis.crest_factor_db < 12.0;
    if hum_likely {
        d.apply_mains_notch = true;
        d.mains_freq = config.voice_mains_hum_hz;
        d.reasoning.push(format!(
            "Mains hum likely (dc={:.4}, floor={:.1}dB, crest={:.1}) -> notch {}Hz + harmonics",
            analysis.dc_offset, analysis.noise_floor_db, analysis.crest_factor_db, d.mains_freq
        ));
    } else {
        d.reasoning.push("No mains hum -> skip notch".into());
    }

    // Stereo-to-mono phase check
    if analysis.num_channels == 2 {
        d.is_stereo_input = true;
        d.apply_phase_correction = true;
        d.reasoning
            .push("Stereo input (2ch) -> phase-aware mono downmix".into());
    } else if analysis.num_channels > 2 {
        d.reasoning.push(format!(
            "Multi-channel input ({}ch) -> standard ffmpeg -ac 1 downmix",
            analysis.num_channels
        ));
    }

    // Noise reduction
    if analysis.noise_floor_db > -30.0 || analysis.estimated_snr_db < 10.0 {
        d.apply_denoise = true;
        d.denoise_strength_db = d.denoise_strength_db.max(30);
        d.prefer_rnnoise = true;
        d.reasoning.push(format!(
            "Heavy noise (floor={:.1}dB, SNR={:.1}dB) -> aggressive denoise {}dB",
            analysis.noise_floor_db, analysis.estimated_snr_db, d.denoise_strength_db
        ));
    } else if analysis.noise_floor_db > -40.0 || analysis.estimated_snr_db < 20.0 {
        d.apply_denoise = true;
        d.denoise_strength_db = d.denoise_strength_db.max(18);
        d.prefer_rnnoise = true;
        d.reasoning.push(format!(
            "Moderate noise (floor={:.1}dB, SNR={:.1}dB) -> denoise {}dB",
            analysis.noise_floor_db, analysis.estimated_snr_db, d.denoise_strength_db
        ));
    } else if analysis.noise_floor_db > noise_thresh {
        d.apply_denoise = true;
        d.denoise_strength_db = d.denoise_strength_db.min(12);
        d.prefer_rnnoise = false;
        d.reasoning.push(format!(
            "Light noise (floor={:.1}dB) -> gentle denoise {}dB",
            analysis.noise_floor_db, d.denoise_strength_db
        ));
    } else {
        d.apply_denoise = false;
        d.reasoning.push(format!(
            "Clean audio (floor={:.1}dB, SNR={:.1}dB) -> skip denoise",
            analysis.noise_floor_db, analysis.estimated_snr_db
        ));
    }

    // Expander settings (smooth noise reduction between phrases)
    if config.voice_expander_enabled {
        if analysis.noise_floor_db > -35.0 || analysis.estimated_snr_db < 14.0 {
            d.apply_expander = true;
            d.expander_threshold = d.expander_threshold.max(0.032);
            d.expander_ratio = d.expander_ratio.max(2.8);
            d.expander_range = d.expander_range.min(0.18);
            d.expander_attack_ms = d.expander_attack_ms.min(10);
            d.expander_release_ms = d.expander_release_ms.max(300);
            d.reasoning.push(format!(
                "Heavy background (floor={:.1}dB, SNR={:.1}dB) -> stronger expander",
                analysis.noise_floor_db, analysis.estimated_snr_db
            ));
        } else if analysis.noise_floor_db > -45.0 || analysis.estimated_snr_db < 24.0 {
            d.apply_expander = true;
            d.expander_threshold = d.expander_threshold.max(0.024);
            d.expander_ratio = d.expander_ratio.max(2.2);
            d.expander_range = d.expander_range.min(0.22);
            d.expander_attack_ms = d.expander_attack_ms.min(12);
            d.expander_release_ms = d.expander_release_ms.max(240);
            d.reasoning
                .push("Moderate background -> medium expander".into());
        } else {
            d.apply_expander = true;
            d.expander_threshold = d.expander_threshold.min(0.018);
            d.expander_ratio = d.expander_ratio.min(1.6);
            d.expander_range = d.expander_range.max(0.30);
            d.expander_attack_ms = d.expander_attack_ms.max(15);
            d.expander_release_ms = d.expander_release_ms.min(180);
            d.reasoning.push("Clean room -> gentle expander".into());
        }
    } else {
        d.apply_expander = false;
        d.reasoning
            .push("Expander disabled in config -> skip".into());
    }

    // Frequency filtering
    let rumble_detected = analysis.noise_floor_db > -38.0 && analysis.crest_factor_db < 8.0;
    if rumble_detected {
        d.highpass_hz = 150;
        d.lowpass_hz = 7200;
        d.reasoning.push(format!(
            "Low rumble detected (floor={:.1}dB, crest={:.1}) -> highpass=150Hz, lowpass=7200Hz",
            analysis.noise_floor_db, analysis.crest_factor_db
        ));
    } else if analysis.noise_floor_db > -35.0 {
        d.highpass_hz = 120;
        d.lowpass_hz = 7000;
        d.reasoning
            .push("Noisy environment -> highpass=120Hz, lowpass=7000Hz".into());
    } else if analysis.noise_floor_db > -45.0 {
        d.highpass_hz = 100;
        d.lowpass_hz = 7500;
        d.reasoning
            .push("Moderate noise -> highpass=100Hz, lowpass=7500Hz".into());
    } else {
        d.highpass_hz = 65;
        d.lowpass_hz = 8000;
        d.reasoning
            .push("Clean recording -> gentle band 65Hz-8000Hz".into());
    }

    // Compression
    if analysis.loudness_range > 15.0 || analysis.dynamic_range_db > 40.0 {
        d.apply_compressor = true;
        d.use_multiband = config.voice_multiband_enabled;
        d.compressor_ratio = d.compressor_ratio.max(3.5);
        d.compressor_threshold_db = d.compressor_threshold_db.min(-24);
        d.compressor_makeup_db = d.compressor_makeup_db.max(4.0);
        d.reasoning.push(format!(
            "Wide DR (LRA={:.1}LU, DR={:.1}dB) -> {} compression {:.1}:1",
            analysis.loudness_range,
            analysis.dynamic_range_db,
            if d.use_multiband {
                "multiband"
            } else {
                "single-band"
            },
            d.compressor_ratio
        ));
    } else if analysis.loudness_range > lra_thresh || analysis.dynamic_range_db > 30.0 {
        d.apply_compressor = true;
        d.use_multiband = false;
        d.compressor_ratio = d.compressor_ratio.max(2.2);
        d.compressor_threshold_db = d.compressor_threshold_db.min(-22);
        d.compressor_makeup_db = d.compressor_makeup_db.max(2.0);
        d.reasoning.push(format!(
            "Moderate DR (LRA={:.1}LU) -> single-band compression {:.1}:1",
            analysis.loudness_range, d.compressor_ratio
        ));
    } else {
        d.apply_compressor = false;
        d.reasoning.push(format!(
            "Compact DR (LRA={:.1}LU) -> skip compressor",
            analysis.loudness_range
        ));
    }

    // Silence trimming
    let significant_silence =
        analysis.silence_ratio > silence_thresh || analysis.total_silence_sec > 0.5;
    if significant_silence {
        d.apply_silence_trim = true;
        d.silence_threshold_db = if analysis.noise_floor_db > -40.0 {
            -42
        } else {
            -50
        };
        d.reasoning.push(format!(
            "Silence {:.0}% ({:.2}s) -> trim (threshold={}dB)",
            analysis.silence_ratio * 100.0,
            analysis.total_silence_sec,
            d.silence_threshold_db
        ));
    } else {
        d.apply_silence_trim = false;
        d.reasoning.push(format!(
            "Minimal silence {:.0}% -> skip trim",
            analysis.silence_ratio * 100.0
        ));
    }

    // De-essing
    let bright_signal = analysis.crest_factor_db > 10.0 && analysis.noise_floor_db < -40.0;
    let hot_signal = analysis.peak_level_db > -3.0 && analysis.noise_floor_db < -35.0;
    if bright_signal || hot_signal {
        d.apply_deess = true;
        if analysis.crest_factor_db > 14.0 {
            d.deess_frequency = 5000;
            d.deess_intensity = 0.6;
            d.reasoning.push(format!(
                "Strong sibilance likely (crest={:.1}, peak={:.1}dB) -> de-ess 5kHz i=0.6",
                analysis.crest_factor_db, analysis.peak_level_db
            ));
        } else {
            d.deess_frequency = 5500;
            d.deess_intensity = 0.35;
            d.reasoning.push(format!(
                "Mild sibilance likely (crest={:.1}) -> de-ess 5.5kHz i=0.35",
                analysis.crest_factor_db
            ));
        }
    } else {
        d.reasoning
            .push("No sibilance concern -> skip de-ess".into());
    }

    // Warmth EQ
    let thin_recording = analysis.crest_factor_db > 12.0
        && analysis.rms_level_db < -22.0
        && analysis.noise_floor_db < -45.0;
    let denoise_stripped_warmth = d.apply_denoise && d.denoise_strength_db >= 20;
    if thin_recording || denoise_stripped_warmth {
        d.apply_warmth_eq = true;
        d.warmth_gain_db = if denoise_stripped_warmth { 2.5 } else { 1.8 };
        d.reasoning.push(format!(
            "Thin/cold voice {} -> warmth +{:.1}dB @ 250Hz",
            if denoise_stripped_warmth {
                "(denoise stripped lows)"
            } else {
                "(high crest, low rms)"
            },
            d.warmth_gain_db
        ));
    } else {
        d.reasoning.push("Voice body ok -> skip warmth EQ".into());
    }

    // Presence / clarity boost
    let muffled = analysis.rms_level_db < -28.0 && analysis.peak_level_db < -8.0;
    if d.apply_denoise && d.denoise_strength_db >= 15 {
        d.apply_presence_boost = true;
        d.presence_freq = 3000;
        d.presence_gain_db = if d.denoise_strength_db >= 25 {
            3.5
        } else {
            2.0
        };
        d.reasoning.push(format!(
            "Denoise {}dB can dull voice -> presence +{:.1}dB @ {}Hz",
            d.denoise_strength_db, d.presence_gain_db, d.presence_freq
        ));
    } else if muffled {
        d.apply_presence_boost = true;
        d.presence_freq = 3200;
        d.presence_gain_db = 2.5;
        d.reasoning.push(format!(
            "Muffled recording (rms={:.1}dB, peak={:.1}dB) -> presence +2.5dB @ 3200Hz",
            analysis.rms_level_db, analysis.peak_level_db
        ));
    } else if d.apply_denoise && d.denoise_strength_db >= 8 {
        d.apply_presence_boost = true;
        d.presence_freq = 3200;
        d.presence_gain_db = 1.0;
        d.reasoning
            .push("Light denoise -> subtle presence +1dB @ 3200Hz".into());
    } else {
        d.reasoning
            .push("Voice clarity ok -> skip presence boost".into());
    }

    // Loudness normalization
    d.target_lufs = config.voice_target_lufs.clamp(-24, -10);
    let distance = (analysis.integrated_loudness - d.target_lufs as f64).abs();
    if distance < 3.0 {
        d.target_lra = 11.0;
        d.reasoning.push(format!(
            "Loudness near target ({:.1} vs {}LUFS) -> relaxed LRA=11",
            analysis.integrated_loudness, d.target_lufs
        ));
    } else {
        d.target_lra = 9.0;
        d.reasoning.push(format!(
            "Loudness adjustment needed ({:.1} -> {}LUFS) -> LRA=9",
            analysis.integrated_loudness, d.target_lufs
        ));
    }

    // Adaptive encoding
    if analysis.noise_floor_db < -50.0 && analysis.loudness_range < 8.0 {
        d.adaptive_bitrate_k = Some(20);
        d.reasoning
            .push("Clean + compact speech -> bitrate 20k".into());
    } else if analysis.noise_floor_db > -35.0 || analysis.loudness_range > 14.0 {
        d.adaptive_bitrate_k = Some(32);
        d.reasoning.push(format!(
            "Noisy/complex audio (floor={:.1}dB, LRA={:.1}) -> bitrate 32k",
            analysis.noise_floor_db, analysis.loudness_range
        ));
    } else {
        d.reasoning.push(format!(
            "Standard audio -> default bitrate {}k",
            config.voice_target_bitrate_k
        ));
    }

    if analysis.duration_sec < 4.0
        && analysis.noise_floor_db < -50.0
        && analysis.loudness_range < 7.0
    {
        d.adaptive_sample_rate = Some(16000);
        d.reasoning.push(format!(
            "Short clean message ({:.1}s) -> sample rate 16kHz",
            analysis.duration_sec
        ));
    } else if analysis.noise_floor_db > -35.0 || analysis.crest_factor_db > 14.0 {
        d.adaptive_sample_rate = Some(24000);
        d.reasoning
            .push("Complex/noisy audio -> sample rate 24kHz".into());
    }

    if config.voice_auto_regulation {
        apply_auto_regulation(&mut d, analysis, config);
    }
    apply_filter_aggression_cap(&mut d, config);

    d
}

fn apply_profile_defaults(d: &mut ProcessingDecisions, config: &Config) {
    match config.voice_profile {
        VoiceProcessingProfile::Soft => {
            d.denoise_strength_db = d.denoise_strength_db.min(12);
            d.expander_ratio = d.expander_ratio.min(1.7);
            d.expander_range = d.expander_range.max(0.26);
            d.compressor_ratio = d.compressor_ratio.min(1.9);
            d.deess_intensity = d.deess_intensity.min(0.3);
            d.reasoning
                .push("Profile soft -> prioritize natural tone".into());
        }
        VoiceProcessingProfile::Balanced => {
            d.reasoning
                .push("Profile balanced -> default voice tuning".into());
        }
        VoiceProcessingProfile::Aggressive => {
            d.denoise_strength_db = d.denoise_strength_db.max(16);
            d.expander_ratio = d.expander_ratio.max(2.4);
            d.expander_range = d.expander_range.min(0.2);
            d.compressor_ratio = d.compressor_ratio.max(2.8);
            d.reasoning
                .push("Profile aggressive -> maximize cleanup".into());
        }
        VoiceProcessingProfile::Auto => {
            d.reasoning
                .push("Profile auto -> adaptive per-recording tuning".into());
        }
    }
}

fn apply_auto_regulation(d: &mut ProcessingDecisions, analysis: &AudioAnalysis, config: &Config) {
    let noise_floor_pressure = ((analysis.noise_floor_db + 60.0) / 35.0).clamp(0.0, 1.0);
    let snr_pressure = ((24.0 - analysis.estimated_snr_db) / 24.0).clamp(0.0, 1.0);
    let noise_pressure = (noise_floor_pressure * 0.6 + snr_pressure * 0.4).clamp(0.0, 1.0);
    let speech_density = (1.0 - analysis.silence_ratio).clamp(0.0, 1.0);

    if d.apply_denoise {
        let bump = (noise_pressure * 10.0).round() as i32;
        d.denoise_strength_db = (d.denoise_strength_db + bump).clamp(6, 36);
    }

    if d.apply_expander {
        d.expander_threshold = (d.expander_threshold + noise_pressure * 0.012).clamp(0.008, 0.05);
        d.expander_ratio = (d.expander_ratio + noise_pressure * 1.2).clamp(1.2, 3.8);
        d.expander_range = (d.expander_range - noise_pressure * 0.08).clamp(0.12, 0.40);
        d.expander_release_ms =
            (d.expander_release_ms as f64 + analysis.silence_ratio * 180.0).round() as u32;
        d.expander_release_ms = d.expander_release_ms.clamp(120, 600);

        // Protect continuous speech from pumping artifacts.
        if speech_density > 0.88 {
            d.expander_ratio = d.expander_ratio.min(1.9);
            d.expander_threshold = d.expander_threshold.min(0.022);
            d.expander_range = d.expander_range.max(0.24);
        }
    }

    // Post-cleanup after neural denoise is useful for stationary hiss.
    if d.prefer_rnnoise && d.apply_post_denoise_cleanup {
        d.post_denoise_nr =
            (d.post_denoise_nr + (noise_pressure * 4.0).round() as i32).clamp(3, 12);
        d.post_denoise_nf =
            (d.post_denoise_nf - (noise_pressure * 4.0).round() as i32).clamp(-50, -26);
    }

    if noise_pressure > 0.45 && analysis.silence_ratio > 0.28 {
        d.apply_post_denoise_cleanup = true;
    }

    if noise_pressure > 0.7 && !d.apply_deess {
        d.apply_deess = true;
        d.deess_intensity = (d.deess_intensity + 0.1).clamp(0.2, 0.7);
    }

    d.reasoning.push(format!(
        "Auto regulation -> noise_pressure={:.2}, speech_density={:.2}, exp_ratio={:.2}, denoise={}dB",
        noise_pressure, speech_density, d.expander_ratio, d.denoise_strength_db
    ));

    if matches!(config.voice_profile, VoiceProcessingProfile::Auto) && noise_pressure < 0.2 {
        d.compressor_ratio = d.compressor_ratio.min(2.0);
        d.reasoning
            .push("Auto profile on clean audio -> softer dynamics".into());
    }
}

fn apply_filter_aggression_cap(d: &mut ProcessingDecisions, config: &Config) {
    let denoise_component = if d.apply_denoise {
        (d.denoise_strength_db as f64 / 40.0).clamp(0.0, 1.0) * 0.40
    } else {
        0.0
    };
    let expander_component = if d.apply_expander {
        ((d.expander_ratio - 1.0) / 5.0).clamp(0.0, 1.0) * 0.25
            + ((0.35 - d.expander_range).clamp(0.0, 0.35) / 0.35) * 0.10
    } else {
        0.0
    };
    let compressor_component = if d.apply_compressor {
        ((d.compressor_ratio - 1.0) / 4.0).clamp(0.0, 1.0) * 0.20
    } else {
        0.0
    };
    let deess_component = if d.apply_deess {
        d.deess_intensity.clamp(0.0, 1.0) * 0.05
    } else {
        0.0
    };
    let score = denoise_component + expander_component + compressor_component + deess_component;
    let max_score = config.voice_max_filter_aggression.clamp(0.45, 1.0);

    if score <= max_score {
        return;
    }

    let scale = (max_score / score).clamp(0.5, 1.0);
    if d.apply_denoise {
        d.denoise_strength_db = ((d.denoise_strength_db as f64) * scale).round() as i32;
        d.denoise_strength_db = d.denoise_strength_db.clamp(6, 30);
    }
    if d.apply_expander {
        d.expander_ratio = 1.0 + (d.expander_ratio - 1.0) * scale;
        d.expander_ratio = d.expander_ratio.clamp(1.2, 3.0);
        d.expander_threshold =
            (d.expander_threshold * (1.0 - (1.0 - scale) * 0.4)).clamp(0.008, 0.05);
        d.expander_range = (d.expander_range + (1.0 - scale) * 0.08).clamp(0.12, 0.45);
    }
    if d.apply_compressor {
        d.compressor_ratio = 1.0 + (d.compressor_ratio - 1.0) * scale;
        d.compressor_ratio = d.compressor_ratio.clamp(1.4, 3.0);
    }
    if d.apply_deess {
        d.deess_intensity = (d.deess_intensity * (0.85 + scale * 0.15)).clamp(0.2, 0.7);
    }

    d.reasoning.push(format!(
        "Aggression cap -> score {:.2} limited to {:.2} (scale {:.2})",
        score, max_score, scale
    ));
}
