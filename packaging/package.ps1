# Builds the app, puts everything that ships into target/package/app, and packs it with Velopack.
#
#   packaging/package.ps1 -FfmpegDir <folder with ffmpeg.exe> [-Tag v1.2.3] [-SkipPack]
#
# -SkipPack stops after filling the folder, to try it here without vpk. It only warns about a
# licence or FFmpeg that isn't fit for release, so don't give that folder to anyone.
param(
    [Parameter(Mandatory)][string]$FfmpegDir,
    [string]$Tag,
    [string]$Vpk = 'vpk',
    [switch]$SkipPack
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Set-Location $root

function Stop-Release([string]$why) {
    if (-not $SkipPack) { throw $why }
    Write-Warning $why
}
function Get-Brand([string]$name) {
    $line = Select-String -Path crates/metal-core/src/brand.rs -Pattern "const ${name}: &str = `"([^`"]+)`""
    if (-not $line) { throw "$name not found in brand.rs" }
    $line.Matches[0].Groups[1].Value
}

$version = (Select-String -Path Cargo.toml -Pattern '^version = "([^"]+)"').Matches[0].Groups[1].Value
if ($Tag -and $Tag -ne "v$version") { throw "Tag $Tag doesn't match version $version in Cargo.toml" }
if (-not (Test-Path LICENSE)) { Stop-Release 'There is no LICENSE file. Choose a licence first' }
try { & "$PSScriptRoot/check-ffmpeg.ps1" -Dir $FfmpegDir } catch { Stop-Release $_.Exception.Message }

# Links the C runtime in, so the app runs on PCs without the Visual C++ redistributable.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --workspace --release --locked
if ($LASTEXITCODE) { throw 'The build failed' }

$out = Join-Path $root 'target/package'
$app = Join-Path $out 'app'
if (Test-Path $app) { Remove-Item $app -Recurse -Force }
$licenses = New-Item -ItemType Directory -Force "$app/licenses"
Copy-Item target/release/metal-ui.exe, target/release/metal-daemon.exe, target/release/metal-toast.exe $app
Copy-Item "$FfmpegDir/ffmpeg.exe", "$FfmpegDir/ffprobe.exe", "$FfmpegDir/*.dll" $app
Copy-Item crates/metal-ui/assets/fonts/OFL-*.txt $licenses
Copy-Item packaging/ffmpeg-notice.txt "$licenses/FFmpeg.txt"
Copy-Item "$FfmpegDir/../LICENSE*" "$licenses/FFmpeg-LICENSE.txt"
if (Test-Path LICENSE) { Copy-Item LICENSE $licenses }
& "$PSScriptRoot/notices.ps1" -Out "$licenses/Rust-crates.txt"

if ($SkipPack) { "Ready to try in $app"; return }

# Per-user Setup.exe only: an MSI could install for everyone, and then updating needs an administrator.
& $Vpk pack --packId (Get-Brand PACK_ID) --packTitle (Get-Brand APP_NAME) --packAuthors (Get-Brand APP_NAME) `
    --packVersion $version --packDir $app --mainExe metal-ui.exe --icon packaging/metal-tv.ico --channel win --outputDir "$out/releases"
if ($LASTEXITCODE) { throw 'vpk pack failed' }
