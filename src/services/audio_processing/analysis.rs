use std::path::Path;
use std::time::Duration;

use tokio::process::Command;

use crate::config::Config;

use super::types::AudioAnalysis;

pub(super) async fn analyze_audio(
    config: &Config,
    input_path: &Path,
) -> Result<AudioAnalysis, String> {
    let file_size = tokio::fs::metadata(input_path)
        .await
        .map(|m| m.len())
        .unwrap_or(0);

    if file_size < 20_480 {
        return Err("file too small for analysis (<20KB), using static chain".into());
    }

    let null_dev = if cfg!(windows) { "NUL" } else { "/dev/null" };

    let analysis_filter =
        "astats=metadata=1:reset=0,silencedetect=noise=-45dB:d=0.15,ebur128=metadata=1";

    let result = tokio::time::timeout(Duration::from_secs(3), async {
        Command::new(&config.ffmpeg_bin)
            .arg("-hide_banner")
            .arg("-i")
            .arg(input_path)
            .arg("-vn")
            .arg("-af")
            .arg(analysis_filter)
            .arg("-f")
            .arg("null")
            .arg(null_dev)
            .output()
            .await
    })
    .await;

    let output = match result {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return Err(format!("analysis ffmpeg failed: {}", e)),
        Err(_) => return Err("analysis timed out (3s)".into()),
    };

    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    tracing::debug!("Smart engine raw stderr:\n{}", stderr);
    parse_analysis_output(&stderr)
}

fn parse_analysis_output(stderr: &str) -> Result<AudioAnalysis, String> {
    let mut a = AudioAnalysis::default();

    for line in stderr.lines() {
        let t = line.trim();

        // astats
        if let Some(val) = extract_after(t, "Overall RMS level dB:") {
            a.rms_level_db = parse_f64(val);
        }
        if let Some(val) = extract_after(t, "Overall Peak level dB:") {
            a.peak_level_db = parse_f64(val);
        }
        if let Some(val) = extract_after(t, "RMS trough dB:") {
            a.noise_floor_db = parse_f64(val);
        }
        if let Some(val) = extract_after(t, "Crest factor:") {
            a.crest_factor_db = parse_f64(val);
        }
        if let Some(val) = extract_after(t, "DC offset:") {
            a.dc_offset = parse_f64(val);
        }
        if let Some(val) = extract_after(t, "Flat factor:") {
            a.flat_factor = parse_f64(val);
        }
        if let Some(val) = extract_after(t, "Number of samples:") {
            a.num_samples = val.trim().parse::<u64>().unwrap_or(0);
        }
        if let Some(val) = extract_after(t, "Number of NaNs:") {
            a.num_nans = val.trim().parse::<u64>().unwrap_or(0);
        }
        if let Some(val) = extract_after(t, "Number of Infs:") {
            a.num_infs = val.trim().parse::<u64>().unwrap_or(0);
        }

        // Detect channel count from stream info: "Stream #0:0: Audio: ..., stereo," or "mono,"
        if t.contains("Stream #") && t.contains("Audio:") {
            if t.contains("stereo") {
                a.num_channels = 2;
            } else if t.contains("5.1") {
                a.num_channels = 6;
            }
            // default stays 1 (mono)
        }

        // silencedetect
        if let Some(val) = extract_after(t, "silence_duration:") {
            a.total_silence_sec += parse_f64(val.split_whitespace().next().unwrap_or("0"));
        }

        // ebur128 summary
        if t.starts_with("I:") && t.contains("LUFS") {
            let cleaned = t.replace("LUFS", "").replace("I:", "");
            a.integrated_loudness = parse_f64(cleaned.trim());
        }
        if t.starts_with("LRA:") && t.contains("LU") {
            let cleaned = t.replace("LU", "").replace("LRA:", "");
            a.loudness_range = parse_f64(cleaned.trim());
        }

        // duration
        if t.contains("Duration:") && t.contains(',') {
            if let Some(dur_str) = extract_after(t, "Duration:") {
                a.duration_sec =
                    parse_duration_to_seconds(dur_str.split(',').next().unwrap_or("").trim());
            }
        }
    }

    // Derived fields
    a.dynamic_range_db = a.peak_level_db - a.noise_floor_db;
    a.estimated_snr_db = a.rms_level_db - a.noise_floor_db;
    if a.duration_sec > 0.0 {
        a.silence_ratio = a.total_silence_sec / a.duration_sec;
    }

    Ok(a)
}

fn extract_after<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    line.find(prefix).map(|pos| &line[pos + prefix.len()..])
}

fn parse_f64(s: &str) -> f64 {
    s.trim().parse::<f64>().unwrap_or(0.0)
}

fn parse_duration_to_seconds(s: &str) -> f64 {
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() == 3 {
        let h: f64 = parts[0].trim().parse().unwrap_or(0.0);
        let m: f64 = parts[1].trim().parse().unwrap_or(0.0);
        let sec: f64 = parts[2].trim().parse().unwrap_or(0.0);
        h * 3600.0 + m * 60.0 + sec
    } else {
        0.0
    }
}
