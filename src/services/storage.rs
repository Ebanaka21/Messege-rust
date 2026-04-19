use std::path::PathBuf;
use uuid::Uuid;

/// Save audio bytes to disk and return the relative file path.
pub async fn save_voice_file(
    upload_dir: &str,
    data: &[u8],
    extension: &str,
) -> Result<String, String> {
    let dir = PathBuf::from(upload_dir);
    tokio::fs::create_dir_all(&dir)
        .await
        .map_err(|e| format!("Failed to create upload dir: {}", e))?;

    let filename = format!("{}.{}", Uuid::new_v4(), extension);
    let path = dir.join(&filename);

    tokio::fs::write(&path, data)
        .await
        .map_err(|e| format!("Failed to write file: {}", e))?;

    tracing::info!("Voice file saved: {}", path.display());

    Ok(filename)
}

/// Get the full filesystem path for a voice file.
pub fn voice_file_path(upload_dir: &str, filename: &str) -> PathBuf {
    PathBuf::from(upload_dir).join(filename)
}

/// Validate and normalize public voice filename.
/// Accepts UUID-like names produced by this service and a small safe charset.
pub fn sanitize_voice_filename(filename: &str) -> Option<String> {
    let trimmed = filename.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return None;
    }
    if trimmed.starts_with('.') || trimmed.contains("..") {
        return None;
    }
    if trimmed.contains('/') || trimmed.contains('\\') {
        return None;
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return None;
    }

    let (stem, ext) = trimmed.rsplit_once('.')?;
    if stem.is_empty() || ext.is_empty() {
        return None;
    }

    let ext = ext.to_ascii_lowercase();
    match ext.as_str() {
        "webm" | "ogg" | "wav" | "m4a" | "mp4" => Some(format!("{}.{}", stem, ext)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::sanitize_voice_filename;

    #[test]
    fn sanitize_voice_filename_accepts_valid_name() {
        let value = sanitize_voice_filename("550e8400-e29b-41d4-a716-446655440000.webm");
        assert_eq!(
            value.as_deref(),
            Some("550e8400-e29b-41d4-a716-446655440000.webm")
        );
    }

    #[test]
    fn sanitize_voice_filename_rejects_traversal() {
        assert!(sanitize_voice_filename("../secret.webm").is_none());
        assert!(sanitize_voice_filename("..\\secret.webm").is_none());
        assert!(sanitize_voice_filename("voices/secret.webm").is_none());
    }

    #[test]
    fn sanitize_voice_filename_rejects_unknown_extension() {
        assert!(sanitize_voice_filename("voice.exe").is_none());
    }
}
