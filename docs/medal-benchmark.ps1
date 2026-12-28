# Measures for docs/medal-benchmark.md. Works in the Windows PowerShell that comes with Windows.
param(
    [Parameter(Mandatory)][ValidateSet('Run', 'Idle', 'Save', 'Open', 'Summary')][string]$Mode,
    [ValidateSet('Baseline', 'MetalTV', 'Medal')][string]$App = 'Baseline',
    [string]$Game,                              # Run: the game's program, such as Marvel-Win64-Shipping.exe
    [string]$Exe,                               # Open: full path of the app to open
    [string]$Folder,                            # Save: the folder the app saves clips in
    [string]$Note = '',                         # Anything to remember about this measurement
    [int]$Seconds = 60,
    [int]$Times = 10,                           # Save: how many clips
    [string]$PresentMon = 'C:\Bench\PresentMon.exe',
    [string]$Out = 'C:\Bench\results'
)
$ErrorActionPreference = 'Stop'
$inv = [Globalization.CultureInfo]::InvariantCulture
$patterns = @{
    MetalTV = '^(metal-ui|metal-daemon|metal-toast|ffmpeg|ffprobe)(#\d+)?$'
    Medal   = '^(Medal.*|ffmpeg(#\d+)?|ffprobe(#\d+)?)$'
}
$F8 = 0x77; $F11 = 0x7A
Add-Type -Namespace Bench -Name Keys -MemberDefinition '[DllImport("user32.dll")] public static extern short GetAsyncKeyState(int key);'
New-Item -ItemType Directory -Force $Out | Out-Null

function Wait-Key([int]$key) {
    while ([Bench.Keys]::GetAsyncKeyState($key) -lt 0) { Start-Sleep -Milliseconds 10 }
    while ([Bench.Keys]::GetAsyncKeyState($key) -ge 0) { Start-Sleep -Milliseconds 10 }
}
function Num($value, [int]$digits = 1) { [Math]::Round([double]$value, $digits).ToString($inv) }
function Parse([string]$text) {
    $n = 0.0
    if ([double]::TryParse($text, [Globalization.NumberStyles]::Float, $inv, [ref]$n)) { $n }
}
function Save-Row([string]$file, $row) {
    $row | Export-Csv (Join-Path $Out $file) -Append -NoTypeInformation -Encoding UTF8
    $row | Format-List | Out-Host
}
# Windows PowerShell can't add ordered tables with +.
function Join-Row($first, $usage) {
    foreach ($key in $usage.Keys) { $first[$key] = $usage[$key] }
    $first['Note'] = $Note
    [pscustomobject]$first
}
function Median($values) {
    $s = @($values | Sort-Object)
    if (-not $s.Count) { return }
    $mid = [Math]::Floor($s.Count / 2)
    if ($s.Count % 2) { $s[$mid] } else { ($s[$mid - 1] + $s[$mid]) / 2 }
}

# Wrong apps running would spoil a measurement without anyone noticing.
function Assert-Apps {
    $running = @(Get-Process | ForEach-Object ProcessName)
    $metal = @($running -match '^metal-(ui|daemon)$').Count
    $medal = @($running -match '^Medal').Count
    if ($App -ne 'MetalTV' -and $metal) { throw 'Metal TV is running. Close it first.' }
    if ($App -ne 'Medal' -and $medal) { throw 'Medal is running. Quit it first, also in Task Manager.' }
    if ($App -eq 'MetalTV' -and -not $metal) { throw 'Metal TV is not running.' }
    if ($App -eq 'Medal' -and -not $medal) { throw 'Medal is not running.' }
}

# CPU, memory and GPU of the recorder, from the same counters as Task Manager. These classes have
# English names on every Windows language.
function Get-Sample {
    $rows = @(Get-CimInstance Win32_PerfRawData_PerfProc_Process)
    $mine = @(if ($App -ne 'Baseline') { $rows | Where-Object Name -match $patterns[$App] })
    $ids = @($mine | ForEach-Object { [int]$_.IDProcess })
    $gpu3d = 0.0; $gpuVideo = 0.0; $all3d = 0.0
    foreach ($e in Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine) {
        if ($e.Name -notmatch '^pid_(\d+)_.*engtype_(.*)$') { continue }
        $own = $ids -contains [int]$Matches[1]
        $type = $Matches[2]
        $use = [double]$e.UtilizationPercentage
        if ($type -eq '3D') { $all3d += $use; if ($own) { $gpu3d += $use } }
        elseif ($own -and $type -like 'Video*') { $gpuVideo += $use }
    }
    $cpu = @{}
    foreach ($r in $mine) { $cpu[[int]$r.IDProcess] = [double]$r.PercentProcessorTime }
    [pscustomobject]@{
        At       = [double]$rows[0].Timestamp_Sys100NS
        Cpu      = $cpu
        Idle     = [double]($rows | Where-Object Name -eq 'Idle').PercentProcessorTime
        MemoryMB = [double]($mine | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB
        Each     = @($mine | Group-Object { $_.Name -replace '#\d+$' } | ForEach-Object {
                [pscustomobject]@{ Name = $_.Name; MB = ($_.Group | Measure-Object WorkingSetPrivate -Sum).Sum / 1MB }
            })
        Gpu3d    = $gpu3d; GpuVideo = $gpuVideo; All3d = $all3d
    }
}
function Get-Usage([scriptblock]$more) {
    $samples = @(Get-Sample)
    while (& $more) { Start-Sleep -Seconds 5; $samples += Get-Sample }
    $busy = 0.0
    for ($i = 1; $i -lt $samples.Count; $i++) {
        foreach ($id in $samples[$i].Cpu.Keys) {
            if ($samples[$i - 1].Cpu.ContainsKey($id)) { $busy += $samples[$i].Cpu[$id] - $samples[$i - 1].Cpu[$id] }
        }
    }
    $whole = ($samples[-1].At - $samples[0].At) * [Environment]::ProcessorCount
    $each = $samples | ForEach-Object Each | Group-Object Name | ForEach-Object {
        '{0}={1}' -f $_.Name, (Num ($_.Group | Measure-Object MB -Average).Average)
    }
    [ordered]@{
        AppCpuPct      = Num (100 * $busy / $whole) 2
        PcCpuPct       = Num (100 - 100 * ($samples[-1].Idle - $samples[0].Idle) / $whole)
        AppMemoryMB    = Num ($samples | Measure-Object MemoryMB -Average).Average
        AppMemoryMaxMB = Num ($samples | Measure-Object MemoryMB -Maximum).Maximum
        AppGpu3dPct    = Num ($samples | Measure-Object Gpu3d -Average).Average
        AppGpuVideoPct = Num ($samples | Measure-Object GpuVideo -Average).Average
        PcGpu3dPct     = Num ($samples | Measure-Object All3d -Average).Average
        MemoryEachMB   = $each -join '; '
    }
}

switch ($Mode) {
    'Run' {
        if (-not $Game) { throw 'Say which game: -Game Marvel-Win64-Shipping.exe' }
        if (-not (Test-Path $PresentMon)) { throw "PresentMon isn't at $PresentMon" }
        Assert-Apps
        $csv = Join-Path $Out ('frames-{0}-{1:yyyyMMdd-HHmmss}.csv' -f $App, (Get-Date))
        "Ready: $App. Press F11 in the game when the scene starts."
        Wait-Key $F11
        $arguments = "--process_name `"$Game`" --output_file `"$csv`" --timed $Seconds --terminate_after_timed --no_console_stats --stop_existing_session --no_track_gpu --no_track_input --no_track_display"
        $said = Join-Path $Out 'presentmon'
        $capture = Start-Process $PresentMon $arguments -PassThru -WindowStyle Hidden -RedirectStandardOutput "$said.txt" -RedirectStandardError "$said-errors.txt"
        $usage = Get-Usage { -not $capture.HasExited }
        [Console]::Beep(880, 400)
        if (-not (Test-Path $csv)) {
            Get-Content "$said.txt", "$said-errors.txt" | Out-Host
            throw "PresentMon saw no frames of $Game. Check the name in Task Manager > Details, and that this window runs as administrator."
        }

        # A game can have more than one swap chain; the one with the most frames is the picture.
        $chain = Import-Csv $csv | Group-Object SwapChainAddress | Sort-Object Count -Descending | Select-Object -First 1
        if (-not $chain) { throw "No frames of $Game. Check its name in Task Manager > Details." }
        $column = @('MsBetweenPresents', 'FrameTime') | Where-Object { $chain.Group[0].PSObject.Properties[$_] } | Select-Object -First 1
        if (-not $column) { throw 'This PresentMon has no frame time column that the script knows.' }
        $frameMs = @($chain.Group | ForEach-Object { Parse $_.$column } | Where-Object { $_ -gt 0 } | Sort-Object -Descending)
        $slowest = $frameMs | Select-Object -First ([Math]::Max(1, [Math]::Floor($frameMs.Count / 100)))
        $row = [ordered]@{
            Time    = Get-Date -Format s
            App     = $App
            Game    = $Game
            Frames  = $frameMs.Count
            AvgFps  = Num (1000 / ($frameMs | Measure-Object -Average).Average)
            Low1Fps = Num (1000 / ($slowest | Measure-Object -Average).Average)
        }
        Save-Row 'runs.csv' (Join-Row $row $usage)
    }
    'Idle' {
        Assert-Apps
        $end = (Get-Date).AddSeconds($Seconds)
        $row = [ordered]@{ Time = Get-Date -Format s; App = $App }
        Save-Row 'idle.csv' (Join-Row $row (Get-Usage { (Get-Date) -lt $end }))
    }
    'Save' {
        if (-not $Folder -or -not (Test-Path $Folder)) { throw 'Say where the clips go: -Folder C:\Bench\MetalTV' }
        Assert-Apps
        # Name, size and date of every video. Only looks at them: opening one could get in the app's way.
        function Get-State { (Get-ChildItem $Folder -Recurse -Filter *.mp4 | ForEach-Object { "$($_.FullName)|$($_.Length)|$($_.LastWriteTimeUtc.Ticks)" }) -join "`n" }
        for ($n = 1; $n -le $Times; $n++) {
            $old = Get-State
            "Clip $n of ${Times}: press F8 in the game."
            Wait-Key $F8
            $clock = [Diagnostics.Stopwatch]::StartNew()
            $done = $null
            # Finished once nothing has changed for 3 seconds. The time is that of the last change.
            while ($clock.Elapsed.TotalSeconds -lt 60) {
                $now = Get-State
                if ($now -ne $old) { $done = $clock.Elapsed; $old = $now }
                elseif ($done -and ($clock.Elapsed - $done).TotalSeconds -gt 3) { break }
                Start-Sleep -Milliseconds 20
            }
            $took = if ($done) { Num $done.TotalSeconds 2 } else { '' }
            Save-Row 'saves.csv' ([pscustomobject][ordered]@{ Time = Get-Date -Format s; App = $App; Clip = $n; Seconds = $took; Note = $Note })
            if (-not $done) { Write-Warning 'No clip appeared within 60 seconds.' }
            if ($n -lt $Times) { 'Keep playing. Wait for the beep.'; Start-Sleep -Seconds 65; [Console]::Beep(880, 400) }
        }
    }
    'Open' {
        if ($App -eq 'Baseline') { throw 'Say which app: -App MetalTV or -App Medal' }
        if (-not $Exe -or -not (Test-Path $Exe)) { throw 'Say what to open: -Exe "C:\...\metal-ui.exe"' }
        $name = if ($App -eq 'MetalTV') { '^metal-ui$' } else { '^Medal' }
        if (@(Get-Process | Where-Object ProcessName -match '^(metal-(ui|daemon)$|Medal)').Count) { throw 'Close Metal TV and Medal first.' }
        $clock = [Diagnostics.Stopwatch]::StartNew()
        Start-Process $Exe
        do {
            $shown = Get-Process | Where-Object { $_.ProcessName -match $name -and $_.MainWindowHandle -ne 0 }
        } until ($shown -or $clock.Elapsed.TotalSeconds -gt 60)
        $took = if ($shown) { Num $clock.Elapsed.TotalMilliseconds 0 } else { '' }
        Save-Row 'opens.csv' ([pscustomobject][ordered]@{ Time = Get-Date -Format s; App = $App; Milliseconds = $took; Note = $Note })
    }
    'Summary' {
        $sets = [ordered]@{
            'runs.csv'  = 'AvgFps', 'Low1Fps', 'AppCpuPct', 'PcCpuPct', 'AppMemoryMB', 'AppMemoryMaxMB', 'AppGpu3dPct', 'AppGpuVideoPct', 'PcGpu3dPct'
            'idle.csv'  = 'AppCpuPct', 'AppMemoryMB'
            'saves.csv' = @('Seconds')
            'opens.csv' = @('Milliseconds')
        }
        foreach ($file in $sets.Keys) {
            $path = Join-Path $Out $file
            if (-not (Test-Path $path)) { continue }
            # Runs marked "warm-up" or "bad" stay in the file but don't count.
            $rows = Import-Csv $path | Where-Object Note -notmatch '^(warm-up|bad)'
            $by = switch ($file) { 'runs.csv' { 'Game', 'App' } 'saves.csv' { 'App' } default { 'App', 'Note' } }
            $file
            $rows | Group-Object $by | ForEach-Object {
                $group = $_
                foreach ($m in $sets[$file]) {
                    $v = @($group.Group | ForEach-Object { Parse $_.$m })
                    if (-not $v.Count) { continue }
                    [pscustomobject]@{
                        What = $group.Name; Measure = $m; Count = $v.Count
                        Median = Num (Median $v) 2
                        Lowest = Num ($v | Measure-Object -Minimum).Minimum 2
                        Highest = Num ($v | Measure-Object -Maximum).Maximum 2
                    }
                }
            } | Format-Table -AutoSize | Out-Host
        }
    }
}
