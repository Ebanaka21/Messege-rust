# rust-voice-engine

Rust service for voice messages and call signaling in Nexory chat.

## What It Does

- Uploads voice messages via `multipart/form-data`.
- Optionally post-processes audio with FFmpeg (noise reduction, loudness, filtering).
- Stores voice files on disk and metadata in PostgreSQL.
- Serves voice files with HTTP `Range` support for seekable playback.
- Handles call signaling endpoints: initiate, answer, decline, end, ICE relay.
- Sends realtime events to socket server (`/api/notify`) and mobile push via Expo.

## Main Endpoints

- `GET /health`
- `POST /api/voice/upload` (auth)
- `GET /api/voice/files/:filename`
- `POST /api/calls/initiate` (auth)
- `POST /api/calls/:id/answer` (auth)
- `POST /api/calls/:id/decline` (auth)
- `POST /api/calls/:id/end` (auth)
- `POST /api/calls/:id/ice` (auth)
- `GET /api/calls/config`

## Local Run

1. Copy `.env.example` to `.env`.
2. Set real values for secrets:
   - `DB_PASSWORD`
   - `CLIENT_TOKEN`
   - `JWT_SECRET`
   - `NOTIFY_SECRET`
3. Ensure PostgreSQL is reachable.
4. Ensure FFmpeg path is valid (`FFMPEG_BIN`).
5. Run:

```bash
cargo run
```

Or on Windows:

```bat
start-server.bat
```

## Generate `JWT_SECRET` and `NOTIFY_SECRET`

`JWT_SECRET` is the signing key for JWT validation in this service.  
`NOTIFY_SECRET` is a shared secret sent as `X-Notify-Secret` to socket server and must match `NOTIFY_SECRET` there.

PowerShell (Windows):

```powershell
# JWT_SECRET (hex, 64 bytes)
$b = New-Object byte[] 64
[System.Security.Cryptography.RandomNumberGenerator]::Fill($b)
$jwt = -join ($b | ForEach-Object { $_.ToString("x2") })

# NOTIFY_SECRET (hex, 64 bytes)
$b2 = New-Object byte[] 64
[System.Security.Cryptography.RandomNumberGenerator]::Fill($b2)
$notify = -join ($b2 | ForEach-Object { $_.ToString("x2") })

"JWT_SECRET=$jwt"
"NOTIFY_SECRET=$notify"
```

OpenSSL (Linux/macOS/Windows with OpenSSL):

```bash
openssl rand -hex 64   # JWT_SECRET
openssl rand -hex 64   # NOTIFY_SECRET
```

Then put generated values into `.env`:

```env
JWT_SECRET=your_generated_value
NOTIFY_SECRET=your_generated_value
```

## Quality Commands

```bash
cargo check
cargo clippy --all-targets --all-features
cargo test
```
