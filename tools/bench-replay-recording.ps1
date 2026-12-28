# Measures what instant replay and full recording cost on this PC, alone and together.
#
#   powershell -ExecutionPolicy Bypass -File tools\bench-replay-recording.ps1 -PresentMon <PresentMon-x64.exe>
#
# See docs/bench-replay-recording.md. Runs a separate copy of the recorder on its own pipe with its
# own settings file, so your settings and clips are left alone. The videos it makes are deleted.
param(
    # Intel's PresentMon console program, which measures the game's frame rate.
    [string]$PresentMon,
    # Go without a frame rate.
    [switch]$NoFps,
    # Exe name of the game, such as cs2.exe. Without it, whatever is in front after the countdown.
    [string]$Game,
    # Folder with metal-daemon.exe. Without it, the installed app, then target\release.
    [string]$AppDir,
    [ValidateRange(1, 20)][int]$Rounds = 3,
    [ValidateRange(10, 3600)][int]$MeasureSeconds = 60,
    # Wait before measuring. 0 waits until the replay buffer is full, so its memory has levelled off.
    [ValidateRange(0, 3600)][int]$SettleSeconds = 0,
    [string]$OutDir = (Join-Path $env:USERPROFILE 'metal-tv-benchmark')
)
$ErrorActionPreference = 'Stop'
# Decimal points, whatever the language of Windows.
[Threading.Thread]::CurrentThread.CurrentCulture = [Globalization.CultureInfo]::InvariantCulture

$SampleSeconds = 2
$CountdownSeconds = 15
$TargetName = 'Benchmark target'
$States = @(
    @{ Name = 'neither'; Replay = $false; Recording = $false }
    @{ Name = 'replay only'; Replay = $true; Recording = $false }
    @{ Name = 'recording only'; Replay = $false; Recording = $true }
    @{ Name = 'both'; Replay = $true; Recording = $true }
)

Add-Type -Namespace MetalBench -Name Win32 -MemberDefinition @'
[DllImport("kernel32.dll", SetLastError = true)]
public static extern bool GetSystemTimes(out long idle, out long kernel, out long user);
[DllImport("user32.dll")]
public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")]
public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
'@

function Get-ForegroundPid {
    $id = [uint32]0
    [void][MetalBench.Win32]::GetWindowThreadProcessId([MetalBench.Win32]::GetForegroundWindow(), [ref]$id)
    [int]$id
}

function Start-Hidden([string]$exe, [string[]]$arguments) {
    $info = New-Object Diagnostics.ProcessStartInfo
    $info.FileName = $exe
    $info.Arguments = ($arguments | ForEach-Object { if ($_ -match '\s') { "`"$_`"" } else { $_ } }) -join ' '
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    [Diagnostics.Process]::Start($info)
}

# --- The recorder ---------------------------------------------------------------------------------

function Send-Request([string]$pipe, [hashtable]$request, [int]$timeoutSeconds = 60) {
    $client = New-Object IO.Pipes.NamedPipeClientStream('.', $pipe, [IO.Pipes.PipeDirection]::InOut, [IO.Pipes.PipeOptions]::Asynchronous)
    try {
        $client.Connect(5000)
        $bytes = [Text.Encoding]::UTF8.GetBytes((ConvertTo-Json $request -Compress) + "`n")
        $client.Write($bytes, 0, $bytes.Length)
        $line = (New-Object IO.StreamReader($client, [Text.Encoding]::UTF8)).ReadLineAsync()
        if (-not $line.Wait($timeoutSeconds * 1000)) { throw "The recorder didn't answer '$($request.cmd)'" }
        if (-not $line.Result) { throw "The recorder hung up on '$($request.cmd)'" }
        $answer = ConvertFrom-Json $line.Result
    } finally {
        $client.Dispose()
    }
    if ($answer.type -eq 'error') { throw "The recorder refused '$($request.cmd)': $($answer.message)" }
    $answer
}

function Get-RecorderStatus([string]$pipe) { (Send-Request $pipe @{ cmd = 'get_status' }).status }

# FFmpeg processes started by this recorder. Each is one encoder.
function Get-EncoderPids([int]$daemonPid) {
    @(Get-CimInstance Win32_Process -Filter "ParentProcessId = $daemonPid AND Name = 'ffmpeg.exe'" |
        ForEach-Object { [int]$_.ProcessId } | Sort-Object)
}

function Wait-Until([int]$seconds, [string]$what, [scriptblock]$test) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $last = ''
    while ($clock.Elapsed.TotalSeconds -lt $seconds) {
        try { if (& $test) { return } } catch { $last = " ($($_.Exception.Message))" }
        Start-Sleep -Milliseconds 500
    }
    throw "Gave up waiting for $what$last"
}

# The settings that decide what capture costs, as written in the user's settings file.
function Read-CaptureSettings([string]$path) {
    $found = [ordered]@{
        resolution = '"p1080"'; fps = '60'; video_bitrate_kbps = '14000'; buffer_seconds = '60'
        encoder_override = $null; mic_enabled = 'true'; mic_device_id = $null; noise_gate = 'false'
        voice_track = 'true'; voice_app = $null; game_audio = '"everything"'
    }
    if (Test-Path -LiteralPath $path) {
        foreach ($line in [IO.File]::ReadAllLines($path)) {
            if ($line -match '^\s*\[') { break }
            if ($line -match '^(\w+)\s*=\s*(.+?)\s*$' -and $found.Contains($Matches[1])) {
                $found[$Matches[1]] = $Matches[2]
            }
        }
    }
    $found
}

function ConvertTo-TomlString([string]$text) { '"' + $text.Replace('\', '\\').Replace('"', '\"') + '"' }

function Write-RecorderConfig([string]$path, $capture, [string]$clipsDir, [string]$gameExe, [bool]$replay) {
    $lines = @("clips_dir = $(ConvertTo-TomlString $clipsDir)")
    foreach ($key in $capture.Keys) { if ($null -ne $capture[$key]) { $lines += "$key = $($capture[$key])" } }
    # With the automatic source, this is what turns the replay buffer on or off. Recording works either way.
    $lines += "auto_capture_games = $("$replay".ToLowerInvariant())"
    $lines += 'toast_enabled = false', 'hud_enabled = false', 'voice_clip = false', 'webcam_enabled = false'
    $lines += 'clip_hotkey', 'record_hotkey', 'bookmark_hotkey', 'screenshot_hotkey', 'gif_hotkey', 'webcam_hotkey' |
        ForEach-Object { "$_ = `"`"" }
    $lines += '[capture_source]', 'kind = "auto"'
    $lines += '[custom_game_exes]', "$(ConvertTo-TomlString $gameExe) = $(ConvertTo-TomlString $TargetName)"
    [IO.File]::WriteAllLines($path, [string[]]$lines, (New-Object Text.UTF8Encoding $false))
}

# --- Measuring ------------------------------------------------------------------------------------

function Get-SystemTimes {
    $idle = $kernel = $user = [long]0
    if (-not [MetalBench.Win32]::GetSystemTimes([ref]$idle, [ref]$kernel, [ref]$user)) { throw 'GetSystemTimes failed' }
    # Kernel time includes idle time.
    @{ Idle = $idle; Total = $kernel + $user }
}

# CPU time used so far, or $null when Windows won't say (some anti-cheat protects the game).
function Get-CpuSeconds([int[]]$ids) {
    $sum = 0.0
    foreach ($id in $ids) {
        try { $sum += (Get-Process -Id $id).TotalProcessorTime.TotalSeconds } catch { return $null }
    }
    $sum
}

function Get-EngineKind([string]$type) {
    switch -Regex ($type) {
        '^3D' { return '3d' }
        '^Copy' { return 'copy' }
        '^Video ?(Encode|Codec)' { return 'encode' }
    }
    'other'
}

# Use of the graphics card, added up per kind of engine: everything, and Metal TV's part.
function Measure-GpuEngines($rows, [int[]]$metalPids) {
    $use = @{}
    foreach ($kind in '3d', 'copy', 'encode', 'other') { $use["all_$kind"] = 0.0; $use["metal_$kind"] = 0.0 }
    foreach ($row in $rows) {
        if ($row.Name -notmatch '^pid_(\d+)_.*_engtype_(.*)$') { continue }
        $owner = [int]$Matches[1]
        $kind = Get-EngineKind $Matches[2]
        $use["all_$kind"] += [double]$row.UtilizationPercentage
        if ($metalPids -contains $owner) { $use["metal_$kind"] += [double]$row.UtilizationPercentage }
    }
    $use
}

function Get-Sample([int]$gamePid, [int]$daemonPid, [int[]]$encoderPids) {
    $metalPids = @($daemonPid) + $encoderPids
    $sample = [ordered]@{ game_in_front = [int]((Get-ForegroundPid) -eq $gamePid) }

    $metal = @(Get-Process -Id $metalPids -ErrorAction SilentlyContinue)
    $sample.metal_ram_mb = ($metal | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB
    $os = Get-CimInstance Win32_OperatingSystem -Property TotalVisibleMemorySize, FreePhysicalMemory
    $sample.pc_ram_mb = ($os.TotalVisibleMemorySize - $os.FreePhysicalMemory) / 1KB

    foreach ($name in 'all_3d', 'all_copy', 'all_encode', 'all_other', 'metal_3d', 'metal_copy', 'metal_encode', 'metal_other') {
        $sample["gpu_${name}_pct"] = $null
    }
    $sample.pc_vram_mb = $null
    $sample.metal_vram_mb = $null
    # Left empty, never zero, when Windows has no numbers for this graphics card.
    if ($script:HasGpuCounters) {
        try {
            $rows = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter 'UtilizationPercentage > 0')
            $use = Measure-GpuEngines $rows $metalPids
            foreach ($name in $use.Keys) { $sample["gpu_${name}_pct"] = $use[$name] }
            $adapters = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUAdapterMemory)
            $sample.pc_vram_mb = ($adapters | Measure-Object DedicatedUsage -Sum).Sum / 1MB
            $sample.metal_vram_mb = 0.0
            foreach ($row in Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory) {
                if ($row.Name -match '^pid_(\d+)_' -and $metalPids -contains [int]$Matches[1]) {
                    $sample.metal_vram_mb += $row.DedicatedUsage / 1MB
                }
            }
        } catch {
            Write-Warning "Graphics card not read this time: $($_.Exception.Message)"
        }
    }
    $sample
}

# Frame rate from PresentMon's file. Only the swap chain with the most frames counts: overlays have their own.
function Read-FrameTimes([string]$csv) {
    if (-not (Test-Path -LiteralPath $csv)) { return $null }
    $main = @(Import-Csv -LiteralPath $csv) | Group-Object SwapChainAddress | Sort-Object Count -Descending | Select-Object -First 1
    if (-not $main) { return $null }
    if (-not $main.Group[0].PSObject.Properties['MsBetweenPresents']) {
        throw 'This PresentMon writes no MsBetweenPresents column. Use version 2.3.1 or newer'
    }
    $times = New-Object Collections.Generic.List[double]
    foreach ($row in $main.Group) {
        $ms = 0.0
        if ([double]::TryParse($row.MsBetweenPresents, [Globalization.NumberStyles]::Float, [Globalization.CultureInfo]::InvariantCulture, [ref]$ms) -and $ms -gt 0) {
            $times.Add($ms)
        }
    }
    if ($times.Count -lt 100) { return $null }
    $times.Sort()
    $slowest = [int][Math]::Ceiling($times.Count / 100)
    @{
        Frames = $times.Count
        Average = 1000 * $times.Count / ($times | Measure-Object -Sum).Sum
        Low1 = 1000 * $slowest / ($times.GetRange($times.Count - $slowest, $slowest) | Measure-Object -Sum).Sum
    }
}

function Get-Median($values) {
    $sorted = @($values | Where-Object { $null -ne $_ } | Sort-Object)
    if (-not $sorted.Count) { return $null }
    $half = [int][Math]::Floor($sorted.Count / 2)
    if ($sorted.Count % 2) { $sorted[$half] } else { ($sorted[$half - 1] + $sorted[$half]) / 2 }
}

function Get-Average($samples, [string]$name) {
    $values = @($samples | ForEach-Object { $_[$name] } | Where-Object { $null -ne $_ })
    if (-not $values.Count) { return $null }
    ($values | Measure-Object -Average).Average
}

# One state, from starting the recorder to closing it.
function Invoke-Run($state, [int]$round) {
    $row = [ordered]@{
        round = $round; state = $state.Name; valid = 'no'; problem = ''; started = (Get-Date).ToString('s'); encoder = ''
        encoders_running = $null; fps_average = $null; fps_1pct_low = $null; frames = $null
        cpu_pc_pct = $null; cpu_game_pct = $null; cpu_metal_pct = $null; ram_pc_mb = $null; ram_metal_mb = $null
    }
    $gpuColumns = 'gpu_all_3d_pct', 'gpu_all_copy_pct', 'gpu_all_encode_pct', 'gpu_all_other_pct',
        'gpu_metal_3d_pct', 'gpu_metal_copy_pct', 'gpu_metal_encode_pct', 'gpu_metal_other_pct', 'pc_vram_mb', 'metal_vram_mb'
    foreach ($name in $gpuColumns) { $row[$name] = $null }
    $row.game_in_front_pct = $null
    $row.samples = 0

    $label = "r$round-$($state.Name -replace ' ', '-')"
    $dir = Join-Path $script:Out $label
    $clips = Join-Path $dir 'clips'
    [void](New-Item -ItemType Directory -Force $clips)
    $config = Join-Path $dir 'config.toml'
    Write-RecorderConfig $config $script:Capture $clips $script:GameExe $state.Replay
    $pipe = "metal-tv-bench-$([Guid]::NewGuid().ToString('N'))"
    # Replay and recording share one.
    $expected = [int]($state.Replay -or $state.Recording)
    $daemon = $null
    $fps = $null
    try {
        $daemon = Start-Hidden $script:DaemonExe @('--pipe', "\\.\pipe\$pipe", '--config', $config)
        Wait-Until 60 'the recorder to start' { (Send-Request $pipe @{ cmd = 'ping' }).type -eq 'pong' }
        $row.encoder = (Get-RecorderStatus $pipe).encoder

        $work = $null
        if ($state.Replay) {
            Wait-Until 30 'the replay buffer to fill' {
                $status = Get-RecorderStatus $pipe
                if ($status.last_error) { throw $status.last_error }
                if ($status.waiting_for) { throw "waiting for $($status.waiting_for)" }
                $status.state -eq 'buffering' -and $status.buffer_fragments -gt 0
            }
            $source = (Get-RecorderStatus $pipe).active_source_label
            if ($source -notlike "*$TargetName*") { throw "The replay captures '$source' instead of the game" }
        }
        if ($state.Recording) {
            $path = (Send-Request $pipe @{ cmd = 'start_recording'; game_override = $null }).path
            if ((Split-Path (Split-Path $path) -Leaf) -ne $TargetName) { throw 'The recording captures something other than the game' }
            $work = [IO.Path]::ChangeExtension($path, 'recording')
            Wait-Until 30 'the recording to write' { (Test-Path -LiteralPath $work) -and (New-Object IO.FileInfo $work).Length -gt 0 }
        }

        Start-Sleep -Seconds $script:Settle
        $encoders = @(Get-EncoderPids $daemon.Id)
        $row.encoders_running = $encoders.Count
        if ($encoders.Count -ne $expected) { throw "$($encoders.Count) encoders are running instead of $expected" }
        $sizeBefore = if ($work) { (New-Object IO.FileInfo $work).Length }

        # The first answer covers an unknown time, so it's thrown away.
        [void](Get-Sample $script:GamePid $daemon.Id $encoders)
        $csv = Join-Path $dir 'frames.csv'
        if ($script:FpsExe) {
            $fps = Start-Hidden $script:FpsExe @('--process_id', $script:GamePid, '--output_file', $csv,
                '--timed', $MeasureSeconds, '--terminate_after_timed', '--session_name', 'MetalTvBench', '--stop_existing_session',
                '--no_console_stats', '--no_track_gpu', '--no_track_input', '--no_track_display')
        }

        $metalPids = @($daemon.Id) + $encoders
        $system = Get-SystemTimes
        $metalCpu = Get-CpuSeconds $metalPids
        $gameCpu = Get-CpuSeconds $script:GamePid
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $samples = New-Object Collections.Generic.List[object]
        $next = 0.0
        while ($clock.Elapsed.TotalSeconds -lt $MeasureSeconds) {
            $at = $clock.Elapsed.TotalSeconds
            $sample = Get-Sample $script:GamePid $daemon.Id $encoders
            $samples.Add($sample)
            $line = [ordered]@{ round = $round; state = $state.Name; second = [Math]::Round($at, 1) }
            foreach ($name in $sample.Keys) { $line[$name] = if ($null -ne $sample[$name]) { [Math]::Round($sample[$name], 2) } }
            [pscustomobject]$line | Export-Csv (Join-Path $script:Out 'samples.csv') -Append -NoTypeInformation -Encoding UTF8
            $next = [Math]::Max($next + $SampleSeconds, $clock.Elapsed.TotalSeconds)
            $wait = [Math]::Min($next, $MeasureSeconds) - $clock.Elapsed.TotalSeconds
            if ($wait -gt 0) { Start-Sleep -Milliseconds ([int][Math]::Ceiling($wait * 1000)) }
        }
        $seconds = $clock.Elapsed.TotalSeconds
        $systemEnd = Get-SystemTimes
        $metalCpuEnd = Get-CpuSeconds $metalPids
        $gameCpuEnd = Get-CpuSeconds $script:GamePid

        $share = 100 / ($seconds * [Environment]::ProcessorCount)
        $total = $systemEnd.Total - $system.Total
        $row.cpu_pc_pct = 100 * ($total - ($systemEnd.Idle - $system.Idle)) / $total
        if ($null -ne $metalCpu -and $null -ne $metalCpuEnd) { $row.cpu_metal_pct = ($metalCpuEnd - $metalCpu) * $share }
        if ($null -ne $gameCpu -and $null -ne $gameCpuEnd) { $row.cpu_game_pct = ($gameCpuEnd - $gameCpu) * $share }
        $row.ram_pc_mb = Get-Average $samples 'pc_ram_mb'
        $row.ram_metal_mb = Get-Average $samples 'metal_ram_mb'
        foreach ($name in $gpuColumns) { $row[$name] = Get-Average $samples $name }
        $row.game_in_front_pct = 100 * (Get-Average $samples 'game_in_front')
        $row.samples = $samples.Count

        $problems = @()
        # Without a frame rate, the other numbers still count.
        $noFrames = $null
        if ($fps) {
            if (-not $fps.WaitForExit(20000)) { $fps.Kill(); $noFrames = "PresentMon didn't finish" }
            elseif ($fps.ExitCode) { $noFrames = "PresentMon failed with code $($fps.ExitCode)" }
            $frames = Read-FrameTimes $csv
            if ($frames) {
                $row.fps_average = $frames.Average
                $row.fps_1pct_low = $frames.Low1
                $row.frames = $frames.Frames
            } elseif (-not $noFrames) { $noFrames = 'PresentMon saw too few frames from the game' }
        }
        $still = @(Get-EncoderPids $daemon.Id)
        if (($still -join ',') -ne ($encoders -join ',')) { $problems += 'An encoder stopped or restarted' }
        $wanted = if ($state.Recording) { 'recording' } elseif ($state.Replay) { 'buffering' } else { 'idle' }
        $status = Get-RecorderStatus $pipe
        if ($status.state -ne $wanted) { $problems += "The recorder was '$($status.state)' instead of '$wanted'" }
        if ($work -and (New-Object IO.FileInfo $work).Length -le $sizeBefore) { $problems += 'The recording stopped growing' }
        if ($row.game_in_front_pct -lt 95) { $problems += 'The game was not in front the whole time' }
        if (-not $problems) { $row.valid = 'yes' }
        $row.problem = (@($problems) + @($noFrames | Where-Object { $_ })) -join '; '
    } catch {
        $row.problem = $_.Exception.Message
    } finally {
        if ($fps -and -not $fps.HasExited) { $fps.Kill() }
        if ($daemon) {
            try { [void](Send-Request $pipe @{ cmd = 'shutdown' }) } catch { Write-Warning $_.Exception.Message }
            # Its encoders end with it.
            if (-not $daemon.WaitForExit(30000)) { $daemon.Kill(); [void]$daemon.WaitForExit(5000) }
        }
        try { Remove-Item -LiteralPath $clips -Recurse -Force } catch { Write-Warning "Delete $clips yourself: $($_.Exception.Message)" }
    }
    foreach ($name in @($row.Keys)) { if ($row[$name] -is [double]) { $row[$name] = [Math]::Round($row[$name], 2) } }
    [pscustomobject]$row
}

function Write-Summary($rows, [string]$path) {
    $metrics = [ordered]@{
        fps_average = 'Game FPS, average'; fps_1pct_low = 'Game FPS, slowest 1%'
        cpu_pc_pct = 'CPU, whole PC (%)'; cpu_game_pct = 'CPU, game (%)'; cpu_metal_pct = 'CPU, Metal TV (%)'
        gpu_all_3d_pct = 'GPU 3D, whole PC (%)'; gpu_metal_3d_pct = 'GPU 3D, Metal TV (%)'
        gpu_all_copy_pct = 'GPU copy, whole PC (%)'; gpu_metal_copy_pct = 'GPU copy, Metal TV (%)'
        gpu_all_encode_pct = 'GPU video encode, whole PC (%)'; gpu_metal_encode_pct = 'GPU video encode, Metal TV (%)'
        ram_pc_mb = 'RAM, whole PC (MB)'; ram_metal_mb = 'RAM, Metal TV (MB)'
        pc_vram_mb = 'VRAM, whole PC (MB)'; metal_vram_mb = 'VRAM, Metal TV (MB)'
        encoders_running = 'Encoders running'
    }
    $lines = @('# Instant replay and recording: results', '')
    $lines += 'Each cell is the median of the valid runs, with the lowest and highest in brackets. "n/a" was not measured.', ''
    $lines += '| | ' + (($States | ForEach-Object { $_.Name }) -join ' | ') + ' |'
    $lines += '|---|' + ('---:|' * $States.Count)
    $valid = @($rows | Where-Object { $_.valid -eq 'yes' })
    $counts = $States | ForEach-Object { $name = $_.Name; @($valid | Where-Object { $_.state -eq $name }).Count }
    $lines += '| Valid runs | ' + ($counts -join ' | ') + ' |'
    foreach ($metric in $metrics.Keys) {
        $cells = foreach ($state in $States) {
            $values = @($valid | Where-Object { $_.state -eq $state.Name } | ForEach-Object { $_.$metric } | Where-Object { $null -ne $_ } | Sort-Object)
            if ($values.Count) { '{0:0.#} ({1:0.#} to {2:0.#})' -f (Get-Median $values), $values[0], $values[-1] } else { 'n/a' }
        }
        $lines += "| $($metrics[$metric]) | " + ($cells -join ' | ') + ' |'
    }
    $bad = @($rows | Where-Object { $_.valid -ne 'yes' })
    if ($bad.Count) {
        $lines += '', '## Runs left out', ''
        $lines += $bad | ForEach-Object { "- Round $($_.round), $($_.state): $($_.problem)" }
    }
    $noFps = @($valid | Where-Object { $_.problem })
    if ($noFps.Count) {
        $lines += '', '## Runs without a frame rate', ''
        $lines += $noFps | ForEach-Object { "- Round $($_.round), $($_.state): $($_.problem)" }
    }
    $lines += '', '## Notes', ''
    $lines += $script:Notes | ForEach-Object { "- $_" }
    [IO.File]::WriteAllLines($path, [string[]]$lines, (New-Object Text.UTF8Encoding $false))
}

# --- Checks before starting -----------------------------------------------------------------------

if (Get-Process metal-daemon, metal-ui -ErrorAction SilentlyContinue) {
    throw 'Metal TV is running. Right-click its tray icon and quit it, then try again'
}
$folders = if ($AppDir) { @($AppDir) } else {
    (Join-Path $env:LOCALAPPDATA 'MetalTV-App\current'), (Join-Path (Split-Path $PSScriptRoot) 'target\release')
}
$DaemonExe = $folders | ForEach-Object { Join-Path $_ 'metal-daemon.exe' } | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (-not $DaemonExe) { throw "metal-daemon.exe isn't in $($folders -join ' or '). Give its folder with -AppDir" }
$DaemonExe = (Resolve-Path -LiteralPath $DaemonExe).ProviderPath

$FpsExe = $null
if (-not $NoFps) {
    if (-not $PresentMon) { throw 'Give the path of PresentMon with -PresentMon, or use -NoFps to go without a frame rate' }
    if (-not (Test-Path -LiteralPath $PresentMon -PathType Leaf)) { throw "There is no file $PresentMon" }
    $FpsExe = (Resolve-Path -LiteralPath $PresentMon).ProviderPath
    $me = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
    if (-not $me.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'PresentMon needs PowerShell opened with "Run as administrator". Without it, use -NoFps'
    }
}

$HasGpuCounters = $false
try { $HasGpuCounters = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine).Count -gt 0 } catch {}
if (-not $HasGpuCounters) { Write-Warning 'Windows has no usage numbers for this graphics card. The GPU columns will be empty' }

$UserConfig = Join-Path $env:APPDATA 'MetalTV\config.toml'
$Capture = Read-CaptureSettings $UserConfig
$buffer = [int]$Capture.buffer_seconds
$Settle = if ($SettleSeconds) { $SettleSeconds } else { [Math]::Max(30, $buffer + 15) }

$Out = Join-Path $OutDir (Get-Date -Format 'yyyy-MM-dd_HH-mm-ss')
$minutes = [Math]::Ceiling($Rounds * $States.Count * ($Settle + $MeasureSeconds + 15) / 60)
"This takes about $minutes minutes: $Rounds rounds of 4 states. Results go to $Out"

if ($Game) {
    $target = Get-Process ([IO.Path]::GetFileNameWithoutExtension($Game)) -ErrorAction SilentlyContinue |
        Where-Object { $_.MainWindowHandle -ne 0 } | Select-Object -First 1
    if (-not $target) { throw "$Game has no open window" }
}
"Switch to the game now and stay in it. Starting in $CountdownSeconds seconds."
Start-Sleep -Seconds $CountdownSeconds
if (-not $Game) { $target = Get-Process -Id (Get-ForegroundPid) }
$GamePid = $target.Id
$GameExe = "$($target.ProcessName).exe"
if (-not $Game -and $target.ProcessName -match '^(powershell|pwsh|WindowsTerminal|conhost|cmd|explorer)$') {
    throw "The window in front was $GameExe, not a game. Start again and switch to the game during the countdown"
}
"Measuring $GameExe."

[void](New-Item -ItemType Directory -Force $Out)
$Notes = @(
    "Game: $GameExe. $Rounds rounds, $MeasureSeconds seconds measured after $Settle seconds of settling."
    'CPU is the share of all processor cores together. GPU engines of one kind are added up, so cards with several can pass 100%.'
    'Metal TV is metal-daemon.exe and its ffmpeg.exe processes. The app window is closed.'
    "Metal TV's RAM is private bytes, so it differs from Task Manager's working set."
    'In "neither", the recorder runs without capturing.'
)
if ($Settle -lt $buffer) { $Notes += "The replay buffer holds $buffer seconds and was not full yet, so Metal TV's RAM was still rising." }
if (-not $HasGpuCounters) { $Notes += 'Windows had no usage numbers for this graphics card.' }
if ($NoFps) { $Notes += 'The frame rate was not measured (-NoFps).' }

$settings = [ordered]@{}
foreach ($key in $Capture.Keys) { if ($key -ne 'mic_device_id') { $settings[$key] = "$($Capture[$key])".Trim('"') } }
$FpsName = if ($FpsExe) { Split-Path $FpsExe -Leaf }
$os = Get-CimInstance Win32_OperatingSystem
[ordered]@{
    metal_daemon_sha256 = (Get-FileHash -LiteralPath $DaemonExe).Hash
    metal_daemon_path = $DaemonExe
    presentmon = $FpsName
    game = $GameExe
    windows = "$($os.Caption) $($os.Version)"
    cpu = @(Get-CimInstance Win32_Processor | ForEach-Object { $_.Name.Trim() })
    logical_processors = [Environment]::ProcessorCount
    ram_mb = [int]($os.TotalVisibleMemorySize / 1KB)
    gpus = @(Get-CimInstance Win32_VideoController | ForEach-Object {
        [ordered]@{ name = $_.Name; driver = $_.DriverVersion; width = $_.CurrentHorizontalResolution; height = $_.CurrentVerticalResolution; hz = $_.CurrentRefreshRate }
    })
    rounds = $Rounds
    settle_seconds = $Settle
    measure_seconds = $MeasureSeconds
    capture_settings = $settings
} | ConvertTo-Json -Depth 4 | Set-Content (Join-Path $Out 'environment.json') -Encoding UTF8

# --- The runs -------------------------------------------------------------------------------------

$rows = @()
:rounds for ($round = 1; $round -le $Rounds; $round++) {
    for ($i = 0; $i -lt $States.Count; $i++) {
        if (-not (Get-Process -Id $GamePid -ErrorAction SilentlyContinue)) {
            $Notes += 'The game was closed before the end, so later runs are missing.'
            Write-Warning 'The game was closed. Stopping here'
            break rounds
        }
        # Each round starts one state later, so a PC that slowly heats up doesn't count against the same one.
        $state = $States[($i + $round - 1) % $States.Count]
        "Round $round of ${Rounds}: $($state.Name)"
        $row = Invoke-Run $state $round
        if ($row.problem) { Write-Warning $row.problem }
        $rows += $row
        $row | Export-Csv (Join-Path $Out 'runs.csv') -Append -NoTypeInformation -Encoding UTF8
        Write-Summary $rows (Join-Path $Out 'summary.md')
    }
}

[Console]::Beep()
"Done. $(@($rows | Where-Object { $_.valid -eq 'yes' }).Count) of $($Rounds * $States.Count) runs are valid. See $(Join-Path $Out 'summary.md')"
