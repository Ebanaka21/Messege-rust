@echo off
cd /d "%~dp0"

if "%PORT%"=="" set PORT=8090
if "%DB_HOST%"=="" set DB_HOST=127.0.0.1
if "%DB_PORT%"=="" set DB_PORT=5432
if "%DB_USERNAME%"=="" set DB_USERNAME=nexory_gateway
if "%DB_DATABASE%"=="" set DB_DATABASE=nexory_gateway
if "%SOCKET_SERVER_URL%"=="" set SOCKET_SERVER_URL=http://localhost:8080
if "%UPLOAD_DIR%"=="" set UPLOAD_DIR=./uploads/voices
if "%AUTH_SERVICE_URL%"=="" set AUTH_SERVICE_URL=http://127.0.0.1:8000
if "%RUST_LOG%"=="" set RUST_LOG=info

if "%VOICE_PROCESSING_ENABLED%"=="" set VOICE_PROCESSING_ENABLED=true
if "%FFMPEG_BIN%"=="" set FFMPEG_BIN=./tools/ffmpeg/bin/ffmpeg.exe
if "%VOICE_TARGET_BITRATE_K%"=="" set VOICE_TARGET_BITRATE_K=24
if "%VOICE_TARGET_SAMPLE_RATE%"=="" set VOICE_TARGET_SAMPLE_RATE=24000
if "%VOICE_TRIM_SILENCE%"=="" set VOICE_TRIM_SILENCE=false
if "%VOICE_PROFILE%"=="" set VOICE_PROFILE=auto
if "%VOICE_AUTO_REGULATION%"=="" set VOICE_AUTO_REGULATION=true
if "%VOICE_EXPANDER_ENABLED%"=="" set VOICE_EXPANDER_ENABLED=true
if "%VOICE_EXPANDER_THRESHOLD%"=="" set VOICE_EXPANDER_THRESHOLD=0.022
if "%VOICE_EXPANDER_RATIO%"=="" set VOICE_EXPANDER_RATIO=2.0
if "%VOICE_EXPANDER_RANGE%"=="" set VOICE_EXPANDER_RANGE=0.22
if "%VOICE_EXPANDER_ATTACK_MS%"=="" set VOICE_EXPANDER_ATTACK_MS=12
if "%VOICE_EXPANDER_RELEASE_MS%"=="" set VOICE_EXPANDER_RELEASE_MS=220
if "%VOICE_POST_DENOISE_ENABLED%"=="" set VOICE_POST_DENOISE_ENABLED=true
if "%VOICE_POST_DENOISE_NR%"=="" set VOICE_POST_DENOISE_NR=6
if "%VOICE_POST_DENOISE_NF%"=="" set VOICE_POST_DENOISE_NF=-38
if "%VOICE_MAX_FILTER_AGGRESSION%"=="" set VOICE_MAX_FILTER_AGGRESSION=0.82

if "%DB_PASSWORD%"=="" set DB_PASSWORD=CHANGE_ME
if "%CLIENT_TOKEN%"=="" set CLIENT_TOKEN=CHANGE_ME
if "%JWT_SECRET%"=="" set JWT_SECRET=CHANGE_ME_MIN_32_CHARS
if "%NOTIFY_SECRET%"=="" set NOTIFY_SECRET=CHANGE_ME

if "%DB_PASSWORD%"=="CHANGE_ME" echo [WARN] DB_PASSWORD is placeholder. Set real value in your environment or .env
if "%CLIENT_TOKEN%"=="CHANGE_ME" echo [WARN] CLIENT_TOKEN is placeholder. Set real value in your environment or .env
if "%JWT_SECRET%"=="CHANGE_ME_MIN_32_CHARS" echo [WARN] JWT_SECRET is placeholder. Set real value in your environment or .env
if "%NOTIFY_SECRET%"=="CHANGE_ME" echo [WARN] NOTIFY_SECRET is placeholder. Set real value in your environment or .env

cargo run
pause
