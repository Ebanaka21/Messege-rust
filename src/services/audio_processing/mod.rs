mod analysis;
mod decision;
mod engine;
mod filters;
mod types;
mod utils;

use crate::config::Config;

pub use types::PreparedVoice;

pub async fn prepare_voice_payload(
    config: &Config,
    input: &[u8],
    input_extension: &str,
    input_mime: Option<&str>,
) -> PreparedVoice {
    let fallback = engine::passthrough_payload(input, input_extension, input_mime);

    if !config.voice_processing_enabled {
        return fallback;
    }

    match engine::process_with_ffmpeg(config, input, input_extension).await {
        Ok(output) => PreparedVoice {
            bytes: output,
            extension: "webm".to_string(),
            mime: "audio/webm".to_string(),
            processed: true,
        },
        Err(err) => {
            if err.contains("overloaded") {
                tracing::info!("Voice processing skipped (server busy): {}", err);
            } else {
                tracing::warn!(
                    "Voice processing failed, using original: {} (ffmpeg_bin={})",
                    err,
                    config.ffmpeg_bin
                );
            }
            fallback
        }
    }
}
