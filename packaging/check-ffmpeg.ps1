# Fails unless the FFmpeg in $Dir may be redistributed under the LGPL and has everything we use.
# Keep the lists in step with the code: a filter missing here breaks an export on users' PCs.
param([Parameter(Mandatory)][string]$Dir)
$ErrorActionPreference = 'Stop'

$needed = @{
    encoders = 'h264_nvenc h264_amf h264_qsv h264_mf aac mjpeg gif libwebp_anim rawvideo pcm_f32le pcm_s16le'
    decoders = 'h264 aac rawvideo pcm_f32le'
    muxers   = 'mp4 image2 gif webp rawvideo f32le s16le null'
    demuxers = 'mov h264 rawvideo f32le concat lavfi'
    filters  = 'scale pad fps format color crop overlay gblur concat split trim setpts setsar tpad drawbox palettegen paletteuse ' +
        'volume amix amerge aformat aresample anull atrim asetpts apad'
}

$problems = @()
foreach ($name in 'ffmpeg.exe', 'ffprobe.exe') {
    if (-not (Test-Path (Join-Path $Dir $name))) { throw "$name is missing from $Dir" }
}
$ffmpeg = Join-Path $Dir 'ffmpeg.exe'

$build = & $ffmpeg -hide_banner -version | Out-String
if ($LASTEXITCODE) { throw "$ffmpeg doesn't run" }
foreach ($flag in '--enable-gpl', '--enable-nonfree') {
    if ($build -match [regex]::Escape($flag)) { $problems += "Built with $flag, so it can't ship with the app" }
}

foreach ($kind in $needed.Keys) {
    # Rows look like " V....D h264_mf  Description"; demuxers may add a "d" column and list "mov,mp4,...".
    $have = & $ffmpeg -hide_banner "-$kind" |
        ForEach-Object { if ($_ -match '^\s*[A-Z.|]+\s+(?:d\s+)?(\S+)') { $Matches[1] -split ',' } }
    foreach ($name in $needed[$kind] -split ' ') {
        if ($have -cnotcontains $name) { $problems += "No $name in $kind" }
    }
}

$bsfs = & $ffmpeg -hide_banner -bsfs | ForEach-Object { $_.Trim() }
foreach ($name in 'setts', 'h264_metadata') {
    if ($bsfs -cnotcontains $name) { $problems += "No $name in bsfs" }
}

if ($problems) { throw "This FFmpeg can't be used:`n  " + ($problems -join "`n  ") }
'FFmpeg: LGPL, with everything we use'
