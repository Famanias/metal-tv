# Writes the licence texts of every Rust crate that ends up in our programs.
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
$target = 'x86_64-pc-windows-msvc'

# Only crates that are linked in, not the ones used for building or testing.
$linked = cargo tree --workspace --locked --edges normal --target $target --prefix none --format '{p}' |
    ForEach-Object { if ($_ -match '^(\S+) v(\S+)') { "$($Matches[1]) $($Matches[2])" } } | Sort-Object -Unique
if ($LASTEXITCODE) { throw 'cargo tree failed' }
$metadata = cargo metadata --locked --format-version 1 --filter-platform $target | Out-String | ConvertFrom-Json
$crates = $metadata.packages |
    Where-Object { $_.source -and $linked -contains "$($_.name) $($_.version)" } | Sort-Object name, version

$text = New-Object System.Text.StringBuilder
[void]$text.AppendLine("This app includes the following Rust crates.`r`n")
$missing = @()
$ofUs = @{}
foreach ($crate in $crates) {
    $license = if ($crate.license) { $crate.license } else { 'see below' }
    [void]$text.AppendLine("$($crate.name) $($crate.version) - $license - $($crate.repository)")
    $dir = Split-Path $crate.manifest_path
    $files = Get-ChildItem $dir -File | Where-Object { $_.Name -match '^(LICEN[SC]E|COPYING|NOTICE|UNLICENSE|COPYRIGHT)' }
    if (-not $files) {
        # Some packages leave their licence out. Those are copied from the projects' repositories.
        $name = if ($crate.repository -match '/emilk/egui') { 'egui' } else { $crate.name }
        $files = @(Get-Item "$PSScriptRoot\licenses\$name.txt" -ErrorAction SilentlyContinue)
        # The fonts egui carries have their own, and some projects use a folder.
        $files += @(Get-ChildItem "$dir\fonts\*.txt", "$dir\LICENSES\*.txt" -ErrorAction SilentlyContinue)
    }
    if (-not $files) { $missing += "$($crate.name) $($crate.version) ($license)" }
    foreach ($file in $files) {
        $body = [IO.File]::ReadAllText($file.FullName).Trim()
        if (-not $ofUs.ContainsKey($body)) { $ofUs[$body] = @() }
        $ofUs[$body] += $crate.name
    }
}
# Many crates share the same text, so print each once.
foreach ($entry in $ofUs.GetEnumerator() | Sort-Object { $_.Value[0] }) {
    $names = ($entry.Value | Sort-Object -Unique) -join ', '
    [void]$text.AppendLine("`r`n$('=' * 80)`r`n$names`r`n$('=' * 80)`r`n$($entry.Key)")
}
[IO.File]::WriteAllText($Out, $text.ToString())
"$($crates.Count) crates, $($ofUs.Count) licence texts"
if ($missing) { throw "Add the licence of these to packaging/licenses: $($missing -join '; ')" }
