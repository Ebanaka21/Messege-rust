use std::path::PathBuf;
use std::time::Duration;

use tokio::process::Command;
use uuid::Uuid;

use crate::config::Config;

use super::analysis::analyze_audio;
use super::decision::decide_processing;
use super::filters::{build_adaptive_filter_chain, build_static_filter_chain};
use super::types::PreparedVoice;
use super::utils::{mime_for_extension, sanitize_extension};

/// Configurable concurrency limit, initialized on first use from config.
static FFMPEG_SEMAPHORE: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();

/// Cached result of ffmpeg binary check (verified once, reused for all calls).
static FFMPEG_VERIFIED: std::sync::OnceLock<()> = std::sync::OnceLock::new();

struct TempGuard {
    paths: Vec<PathBuf>,
}

impl TempGuard {
    fn new() -> Self {
        Self { paths: Vec::new() }
    }
    fn track(&mut self, path: PathBuf) {
        self.paths.push(path);
    }
}

impl Drop for TempGuard {
    fn drop(&mut self) {
        for path in &self.paths {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Validate input looks like a known audio format (magic bytes check).
fn validate_audio_magic(data: &[u8]) -> Result<(), String> {
    if data.len() < 12 {
        return Err("input too small to be valid audio (<12 bytes)".into());
    }
    let recognised =
        // WebM / MKV (EBML header)
        data.starts_with(&[0x1A, 0x45, 0xDF, 0xA3])
        // OGG container
        || data.starts_with(b"OggS")
        // WAV (RIFF...WAVE)
        || (data.starts_with(b"RIFF") && &data[8..12] == b"WAVE")
        // FLAC
        || data.starts_with(b"fLaC")
        // MP3 with ID3 tag
        || data.starts_with(b"ID3")
        // MP3 sync word (0xFF Ex or 0xFF Fx)
        || (data[0] == 0xFF && (data[1] & 0xE0) == 0xE0)
        // MP4 / M4A (ftyp box at offset 4)
        || &data[4..8] == b"ftyp"
        // AMR
        || data.starts_with(b"#!AMR");

    if recognised {
        Ok(())
    } else {
        Err(format!(
            "unrecognised audio format (magic: {:02X} {:02X} {:02X} {:02X})",
            data[0], data[1], data[2], data[3]
        ))
    }
}

// Core processing

pub(super) fn passthrough_payload(
    input: &[u8],
    input_extension: &str,
    input_mime: Option<&str>,
) -> PreparedVoice {
    let ext = sanitize_extension(input_extension).unwrap_or_else(|| "webm".to_string());
    let mime = input_mime
        .map(|m| m.to_string())
        .unwrap_or_else(|| mime_for_extension(&ext).to_string());

    PreparedVoice {
        bytes: input.to_vec(),
        extension: ext,
        mime,
        processed: false,
    }
}

pub(super) async fn process_with_ffmpeg(
    config: &Config,
    input: &[u8],
    input_extension: &str,
) -> Result<Vec<u8>, String> {
    // Input validation
    if input.is_empty() {
        return Err("empty input audio".into());
    }
    if input.len() < 128 {
        return Err("input audio too small to process (<128 bytes)".into());
    }
    validate_audio_magic(input)?;

    // FFmpeg binary pre-check (cached after first success)
    if FFMPEG_VERIFIED.get().is_none() {
        let probe = tokio::time::timeout(Duration::from_secs(3), async {
            Command::new(&config.ffmpeg_bin)
                .arg("-version")
                .output()
                .await
        })
        .await
        .map_err(|_| "ffmpeg -version timed out (3s)".to_string())?
        .map_err(|e| format!("ffmpeg '{}' unreachable: {}", config.ffmpeg_bin, e))?;
        if probe.status.success() {
            let _ = FFMPEG_VERIFIED.set(());
        } else {
            return Err(format!(
                "ffmpeg -version failed (exit {:?})",
                probe.status.code()
            ));
        }
    }

    // Concurrency guard with overload passthrough
    let sem = FFMPEG_SEMAPHORE
        .get_or_init(|| tokio::sync::Semaphore::new(config.voice_max_concurrent.max(1)));
    let _permit = if config.voice_overload_timeout_ms == 0 {
        sem.try_acquire().map_err(|_| {
            tracing::warn!(
                "Processing overloaded (0ms timeout, {} slots full)",
                config.voice_max_concurrent
            );
            "processing overloaded".to_string()
        })?
    } else {
        tokio::time::timeout(
            Duration::from_millis(config.voice_overload_timeout_ms),
            sem.acquire(),
        )
        .await
        .map_err(|_| {
            tracing::warn!(
                "Processing overloaded - {} slots busy >{}ms, serving raw",
                config.voice_max_concurrent,
                config.voice_overload_timeout_ms
            );
            "processing overloaded".to_string()
        })?
        .map_err(|_| "semaphore closed".to_string())?
    };

    let temp_dir = std::env::temp_dir().join("nexory-voice-engine");
    tokio::fs::create_dir_all(&temp_dir)
        .await
        .map_err(|e| format!("create temp dir failed: {}", e))?;

    let source_ext = sanitize_extension(input_extension).unwrap_or_else(|| "webm".to_string());
    let job_id = Uuid::new_v4().to_string();
    let input_path = temp_dir.join(format!("voice-in-{}.{}", job_id, source_ext));
    let output_path = temp_dir.join(format!("voice-out-{}.webm", job_id));

    // RAII guard: temp files are cleaned up even on early return or panic.
    let mut _guard = TempGuard::new();
    _guard.track(input_path.clone());
    _guard.track(output_path.clone());

    tokio::fs::write(&input_path, input)
        .await
        .map_err(|e| format!("write temp input failed: {}", e))?;

    // Decide filter chain: smart (2-pass) or static (1-pass)
    let (af, smart_bitrate, smart_sample_rate, _used_smart) = if config.voice_smart_engine_enabled {
        match analyze_audio(config, &input_path).await {
            Ok(analysis) => {
                let decisions = decide_processing(&analysis, config);

                tracing::info!(
                    "Smart engine [{}]: rms={:.1}dB peak={:.1}dB floor={:.1}dB \
                     SNR={:.1}dB dc={:.4} flat={:.1} crest={:.1} ch={} \
                     silence={:.0}% loudness={:.1}LUFS LRA={:.1}LU dur={:.1}s",
                    job_id,
                    analysis.rms_level_db,
                    analysis.peak_level_db,
                    analysis.noise_floor_db,
                    analysis.estimated_snr_db,
                    analysis.dc_offset,
                    analysis.flat_factor,
                    analysis.crest_factor_db,
                    analysis.num_channels,
                    analysis.silence_ratio * 100.0,
                    analysis.integrated_loudness,
                    analysis.loudness_range,
                    analysis.duration_sec,
                );
                for reason in &decisions.reasoning {
                    tracing::info!("Smart engine [{}]: {}", job_id, reason);
                }

                let br = decisions.adaptive_bitrate_k;
                let sr = decisions.adaptive_sample_rate;
                let chain = build_adaptive_filter_chain(&decisions, config);
                (chain, br, sr, true)
            }
            Err(err) => {
                tracing::warn!(
                    "Smart analysis failed [{}], fallback to static: {}",
                    job_id,
                    err
                );
                (build_static_filter_chain(config), None, None, false)
            }
        }
    } else {
        (build_static_filter_chain(config), None, None, false)
    };

    let bitrate = smart_bitrate
        .unwrap_or(config.voice_target_bitrate_k)
        .clamp(12, 64);
    let sample_rate = smart_sample_rate
        .unwrap_or(config.voice_target_sample_rate)
        .clamp(8000, 48000);

    // Main encoding (15s timeout)
    let output = tokio::time::timeout(Duration::from_secs(15), async {
        Command::new(&config.ffmpeg_bin)
            .arg("-hide_banner")
            .arg("-loglevel")
            .arg("error")
            .arg("-y")
            .arg("-i")
            .arg(&input_path)
            .arg("-vn")
            .arg("-ac")
            .arg("1")
            .arg("-ar")
            .arg(sample_rate.to_string())
            .arg("-c:a")
            .arg("libopus")
            .arg("-b:a")
            .arg(format!("{}k", bitrate))
            .arg("-vbr")
            .arg("on")
            .arg("-compression_level")
            .arg("10")
            .arg("-application")
            .arg("voip")
            .arg("-af")
            .arg(&af)
            .arg(&output_path)
            .output()
            .await
    })
    .await
    .map_err(|_| "ffmpeg encoding timed out (15s limit)".to_string())?
    .map_err(|e| format!("failed to run ffmpeg: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(format!(
            "ffmpeg exit {:?}: {}",
            output.status.code(),
            stderr
        ));
    }

    // Remux pass: ensures WebM Duration element is written correctly.
    // MediaRecorder input often lacks duration metadata; after encoding,
    // a copy-remux lets FFmpeg scan the full stream and write the real Duration
    // into the new SeekHead so browsers don't stop playback early.
    let final_path = temp_dir.join(format!("voice-final-{}.webm", job_id));
    _guard.track(final_path.clone());

    let remux_ok = tokio::time::timeout(Duration::from_secs(10), async {
        Command::new(&config.ffmpeg_bin)
            .arg("-hide_banner")
            .arg("-loglevel")
            .arg("error")
            .arg("-y")
            .arg("-i")
            .arg(&output_path)
            .arg("-c")
            .arg("copy")
            .arg(&final_path)
            .output()
            .await
    })
    .await
    .ok()
    .and_then(|r| r.ok())
    .map(|o| o.status.success())
    .unwrap_or(false);

    let read_path = if remux_ok { &final_path } else { &output_path };

    let encoded = tokio::fs::read(read_path)
        .await
        .map_err(|e| format!("read temp output failed: {}", e))?;

    // Output sanity checks
    if encoded.is_empty() {
        return Err("ffmpeg produced empty output".into());
    }
    if encoded.len() < 64 {
        return Err(format!(
            "ffmpeg output suspiciously small ({} bytes)",
            encoded.len()
        ));
    }
    // Output size explosion guard
    if encoded.len() > input.len() * 5 {
        tracing::warn!(
            "Output unexpectedly large [{}]: {}KB -> {}KB ({:.1}x ratio)",
            job_id,
            input.len() / 1024,
            encoded.len() / 1024,
            encoded.len() as f64 / input.len() as f64
        );
    }
    // Verify output is valid WebM/EBML
    if encoded.len() >= 4 && !encoded.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        tracing::warn!(
            "Output may not be valid WebM [{}] (magic: {:02X} {:02X} {:02X} {:02X})",
            job_id,
            encoded[0],
            encoded[1],
            encoded[2],
            encoded[3]
        );
    }

    // TempGuard handles cleanup on drop (even on early return / panic)
    Ok(encoded)
}
