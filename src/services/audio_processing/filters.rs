use crate::config::Config;

use super::types::ProcessingDecisions;

fn build_expander_filter(
    threshold: f64,
    ratio: f64,
    range: f64,
    attack_ms: u32,
    release_ms: u32,
) -> String {
    format!(
        "agate=mode=downward:threshold={:.3}:ratio={:.2}:range={:.2}:attack={}:release={}:knee=2.5:detection=rms:link=average",
        threshold.clamp(0.005, 0.2),
        ratio.clamp(1.1, 8.0),
        range.clamp(0.05, 1.0),
        attack_ms.clamp(1, 1000),
        release_ms.clamp(10, 3000)
    )
}

fn build_post_denoise_cleanup(nr: i32, nf: i32) -> String {
    format!(
        "afftdn=nr={}:nf={}:tn=1",
        nr.clamp(0, 20),
        nf.clamp(-80, -20)
    )
}

pub(super) fn build_static_filter_chain(config: &Config) -> String {
    let highpass_hz = config.voice_highpass_hz.clamp(40, 250);
    let lowpass_hz = config
        .voice_lowpass_hz
        .clamp(2500, 12000)
        .max(highpass_hz + 300);
    let lufs_target = config.voice_target_lufs.clamp(-24, -10);
    let denoise_amount = config.voice_denoise_amount_db.clamp(0, 40);

    let mut filters = vec![
        format!("highpass=f={}", highpass_hz),
        format!("lowpass=f={}", lowpass_hz),
    ];

    let rnnoise_model = config.voice_rnnoise_model_path.trim();
    if config.voice_rnnoise_enabled && !rnnoise_model.is_empty() {
        let escaped = rnnoise_model
            .replace('\\', "\\\\")
            .replace(':', "\\:")
            .replace('\'', "\\'");
        filters.push(format!("arnndn=m='{}':mix=1.0", escaped));
        if config.voice_post_denoise_enabled {
            filters.push(build_post_denoise_cleanup(
                config.voice_post_denoise_nr,
                config.voice_post_denoise_nf,
            ));
        }
    } else if config.voice_denoise_enabled {
        filters.push(format!("afftdn=nr={}:nf=-34:tn=1", denoise_amount));
    }

    if config.voice_expander_enabled {
        filters.push(build_expander_filter(
            config.voice_expander_threshold,
            config.voice_expander_ratio,
            config.voice_expander_range,
            config.voice_expander_attack_ms,
            config.voice_expander_release_ms,
        ));
    }

    if config.voice_trim_silence {
        filters.push(
            "silenceremove=start_periods=1:start_duration=0.12:start_threshold=-48dB\
             :stop_periods=1:stop_duration=0.2:stop_threshold=-50dB"
                .to_string(),
        );
    }

    if config.voice_compressor_enabled {
        filters.push(
            "acompressor=threshold=-22dB:ratio=2.2:attack=18:release=220\
             :makeup=2:knee=3:link=average:detection=rms"
                .to_string(),
        );
    }

    filters.push("alimiter=limit=0.95:level=disabled".to_string());
    filters.push(format!("loudnorm=I={}:TP=-1.5:LRA=9", lufs_target));

    filters.join(",")
}

pub(super) fn build_adaptive_filter_chain(
    decisions: &ProcessingDecisions,
    config: &Config,
) -> String {
    let mut filters: Vec<String> = Vec::new();

    // 0. Error correction (first - fix raw signal defects)
    if decisions.apply_dc_fix {
        filters.push(format!("dcshift=shift={:.6}", decisions.dc_shift));
    }
    if decisions.apply_declip {
        filters.push("adeclip=window=55:overlap=75".to_string());
    }
    if decisions.apply_declick {
        filters.push("adeclick=window=55:overlap=75".to_string());
    }

    // 0b. Phase-aware stereo-to-mono
    if decisions.apply_phase_correction && decisions.is_stereo_input {
        filters.push("aeval=val(0)/2+val(1)/2:c=mono".to_string());
    }

    // 1. Mains hum notch
    if decisions.apply_mains_notch {
        let f = decisions.mains_freq;
        filters.push(format!("bandreject=f={}:width_type=q:w=5", f));
        filters.push(format!("bandreject=f={}:width_type=q:w=5", f * 2));
        filters.push(format!("bandreject=f={}:width_type=q:w=5", f * 3));
        filters.push(format!("bandreject=f={}:width_type=q:w=5", f * 4));
    }

    // 2. Frequency filtering
    filters.push(format!(
        "highpass=f={}",
        decisions.highpass_hz.clamp(40, 250)
    ));
    filters.push(format!(
        "lowpass=f={}",
        decisions
            .lowpass_hz
            .clamp(2500, 12000)
            .max(decisions.highpass_hz + 300)
    ));

    // 3. Noise reduction
    if decisions.apply_denoise {
        let rnnoise_model = config.voice_rnnoise_model_path.trim();
        if decisions.prefer_rnnoise && config.voice_rnnoise_enabled && !rnnoise_model.is_empty() {
            let mix = if decisions.denoise_strength_db >= 25 {
                1.0
            } else if decisions.denoise_strength_db >= 15 {
                0.85
            } else {
                0.7
            };
            let escaped = rnnoise_model
                .replace('\\', "\\\\")
                .replace(':', "\\:")
                .replace('\'', "\\'");
            filters.push(format!("arnndn=m='{}':mix={:.2}", escaped, mix));
            if decisions.apply_post_denoise_cleanup {
                filters.push(build_post_denoise_cleanup(
                    decisions.post_denoise_nr,
                    decisions.post_denoise_nf,
                ));
            }
        } else {
            let nr = decisions.denoise_strength_db.clamp(0, 40);
            let nf = if nr >= 20 { -28 } else { -34 };
            filters.push(format!("afftdn=nr={}:nf={}:tn=1", nr, nf));
            if decisions.apply_post_denoise_cleanup {
                filters.push(build_post_denoise_cleanup(
                    decisions.post_denoise_nr,
                    decisions.post_denoise_nf,
                ));
            }
        }
    }

    // 3b. Smooth background reduction between phrases.
    if config.voice_expander_enabled && decisions.apply_expander {
        filters.push(build_expander_filter(
            decisions.expander_threshold,
            decisions.expander_ratio,
            decisions.expander_range,
            decisions.expander_attack_ms,
            decisions.expander_release_ms,
        ));
    }

    // 4. De-essing
    if decisions.apply_deess {
        let width = 2.0;
        let cut_db = -4.0 * decisions.deess_intensity;
        filters.push(format!(
            "equalizer=f={}:t=q:w={:.1}:g={:.1}",
            decisions.deess_frequency, width, cut_db
        ));
    }

    // 5. Warmth EQ
    if decisions.apply_warmth_eq && decisions.warmth_gain_db > 0.0 {
        filters.push(format!(
            "equalizer=f=250:t=q:w=1.2:g={:.1}",
            decisions.warmth_gain_db
        ));
    }

    // 6. Presence / clarity
    if decisions.apply_presence_boost && decisions.presence_gain_db > 0.0 {
        filters.push(format!(
            "equalizer=f={}:t=q:w=1.8:g={:.1}",
            decisions.presence_freq, decisions.presence_gain_db
        ));
    }

    // 7. Silence trimming (leading only)
    if decisions.apply_silence_trim {
        filters.push(format!(
            "silenceremove=start_periods=1:start_duration=0.12:start_threshold={}dB",
            decisions.silence_threshold_db,
        ));
    }

    // 8. Compression
    if decisions.apply_compressor {
        if decisions.use_multiband {
            filters.push(format!(
                "mcompand=\
                 0.008|0.08 -18/-18|-12/-14|0/0 6 -90 0.02 |\
                 0.01|0.04 {}/-{}|0/0 {} -90 0.02 |\
                 0.008|0.06 -16/-16|-10/-12|0/0 4 -90 0.02 \
                 :300 3000",
                decisions.compressor_threshold_db,
                decisions.compressor_threshold_db.unsigned_abs(),
                decisions.compressor_makeup_db as i32
            ));
        } else {
            filters.push(format!(
                "acompressor=threshold={}dB:ratio={:.1}:attack=18:release=220\
                 :makeup={:.1}:knee=3:link=average:detection=rms",
                decisions.compressor_threshold_db,
                decisions.compressor_ratio,
                decisions.compressor_makeup_db
            ));
        }
    }

    // 9. Limiter
    filters.push("alimiter=limit=0.95:level=disabled".to_string());

    // 10. Loudness normalization
    filters.push(format!(
        "loudnorm=I={}:TP=-1.5:LRA={:.0}",
        decisions.target_lufs, decisions.target_lra
    ));

    filters.join(",")
}
