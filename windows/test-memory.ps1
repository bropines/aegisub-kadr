#requires -Version 7.0
# Run with work/kadr-project/demo.mkv (2s of 24 fps video, 17s of 440 Hz audio).
# Uses a temporary portable profile and a private bridge. No user files are opened.
[CmdletBinding()]
param(
    [string]$Bundle = "$PSScriptRoot\..\outputs\aegisub-kadr-0.8.0-windows-x64",
    [string]$Media = "$PSScriptRoot\..\work\kadr-project\demo.mkv",
    [ValidateRange(4,1000)][int]$Cycles = 40,
    [ValidateRange(2,100)][int]$Warmup = 8,
    [int]$MaxEditorGrowthMiB = 64,
    [int]$MaxServerGrowthMiB = 16,
    [switch]$KeepProfile
)
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ('kadr-memory-' + [guid]::NewGuid().ToString('N'))
$bridge = Join-Path $root 'bridge'
$fixture = Join-Path $root 'тайминг.ass'
$movie = Join-Path $root 'видео.mkv'
$log = Join-Path $root 'editor.log'
$editor = $null
$server = $null
$meter = @{ Rpc=0; Jpeg=0; PeakEditor=0L; PeakServer=0L; MaxMs=0; Slow=''; Wave=0; Latencies=[Collections.Generic.List[double]]::new() }

function Get-BudgetSample {
    $editor.Refresh()
    $server.Refresh()
    if ($editor.HasExited -or $server.HasExited) { throw 'Editor or MCP server exited during test' }
    $editorBytes = $editor.PrivateMemorySize64
    $serverBytes = $server.PrivateMemorySize64
    $meter.PeakEditor = [Math]::Max($meter.PeakEditor,$editorBytes)
    $meter.PeakServer = [Math]::Max($meter.PeakServer,$serverBytes)
    [pscustomobject]@{ Editor=$editorBytes; Server=$serverBytes; Handles=$editor.HandleCount }
}

function Invoke-MemoryRpc([string]$Tool, [hashtable]$Parameters=@{}) {
    $meter.Rpc++
    $request = @{jsonrpc='2.0';id=$meter.Rpc;method='tools/call';params=@{name=$Tool;arguments=$Parameters}}
    $payload = $request | ConvertTo-Json -Compress -Depth 7
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $server.StandardInput.WriteLine($payload)
    $pending = $server.StandardOutput.ReadLineAsync()
    $limit = if ($Tool -like '*_open') { 30000 } else { 10000 }
    if (!$pending.Wait($limit)) { throw "Timeout at RPC $($meter.Rpc) $Tool $($Parameters.action)" }
    $ms = $timer.Elapsed.TotalMilliseconds
    if ($Tool -notlike '*_open') {
        $meter.Latencies.Add($ms)
        if ($ms -gt $meter.MaxMs) {
            $meter.MaxMs=$ms
            $meter.Slow="$Tool $($Parameters.action)"
        }
    }
    if (!$pending.Result) { throw "Unexpected EOF for $Tool" }
    $reply = ConvertFrom-Json -InputObject $pending.Result
    if ($reply.id -ne $meter.Rpc -or !$reply.result -or $reply.result.isError) {
        throw "$Tool failed at RPC $($meter.Rpc) $($reply.error.message) $($reply.result.content[0].text)"
    }
    if ($Parameters.image) {
        $img = $reply.result.content[1]
        if ($img.mimeType -ne 'image/jpeg' -or $img.data.Length -lt 256 -or !$img.data.StartsWith('/9j/')) {
            throw "$Tool returned invalid JPEG"
        }
        $meter.Jpeg++
    }
    $null=Get-BudgetSample
    ConvertFrom-Json -InputObject $reply.result.content[0].text
}

function Get-Waveform([int]$Bins) {
    $wave = Invoke-MemoryRpc audio_waveform @{bins=$Bins}
    if ($wave.peaks.Count -ne $Bins -or $wave.duration_ms -lt 16000) { throw "Bad waveform $Bins" }
    if ($wave.complete -and ($wave.peaks[0] -le 0 -or $wave.peaks[-1] -le 0)) {throw 'Expected tone at start and end'}
    $meter.Wave++
    return $wave.complete
}

function Invoke-MemoryCycle([int]$Iteration) {
    $target = ($Iteration * 4733) % $seekSpan
    $seek = Invoke-MemoryRpc video_player @{action='seek';time_ms=$target;image=$true}
    if ($seek.playing -or [math]::Abs($seek.time_ms - $target) -gt 50) {throw "Seek stuck at $($seek.time_ms) instead of $target"}
    $step = Invoke-MemoryRpc video_player @{action='step';frames=2;image=$true}
    if ($step.frame -ne ($seek.frame+2)) {throw "Frame step failed at $target"}
    $start = Invoke-MemoryRpc video_player @{action='play'}
    if (!$start.playing) {throw 'Playback did not start'}
    Start-Sleep -Milliseconds 125
    $tick = Invoke-MemoryRpc video_player @{action='status';image=$true}
    $pause = Invoke-MemoryRpc video_player @{action='pause'}
    if (!$tick.playing -or $pause.playing -or $pause.frame -le $step.frame) {
        throw "Stalled playback at cycle $Iteration, frame $($step.frame) -> $($pause.frame)"
    }
    $still = Invoke-MemoryRpc video_player @{action='status';image=$true}
    if ($still.playing -or $still.frame -ne $pause.frame) {throw "Playback did not stop at $($pause.frame)"}
    $bins = @(64,1600,4096,8192)[$Iteration%4]
    if (!(Get-Waveform $bins)) {throw 'Audio decoder stopped progressing'}
}

function Format-Memory([long]$Bytes) { [Math]::Round($Bytes/1MB,2) }

try {
    New-Item -ItemType Directory -Path $bridge -Force | Out-Null
    Write-Host "Temporary profile: $root"
    Copy-Item "$Bundle\Aegisub\*.dll","$Bundle\Aegisub\aegisub.exe","$Bundle\aegisub-kadr.exe" $root
    Copy-Item "$Bundle\Aegisub\automation" $root -Recurse
    Copy-Item "$PSScriptRoot\..\tests\demo.ass" $fixture
    Copy-Item -LiteralPath $Media -Destination $movie
    Set-Content "$root\config.json" '{"Video":{"Untagged Matrix Warning":false,"No YCbCr Matrix in Script":0,"YCbCr Matrix Mismatch":0,"No LayoutRes in Script":0,"LayoutRes Mismatch":0},"App":{"Language":"en_US","First Start":false,"Auto":{"Save":false,"Backup":false,"Check For Updates":false,"Load Linked Files":0}}}' -Encoding utf8NoBOM
    $original=$env:KADR_BRIDGE
    try {
        $env:KADR_BRIDGE=$bridge
        $editor=Start-Process "$root\aegisub.exe" -WindowStyle Hidden -WorkingDirectory $root -PassThru -RedirectStandardError $log
    } finally { $env:KADR_BRIDGE=$original }
    $start=[Diagnostics.ProcessStartInfo]::new("$root\aegisub-kadr.exe")
    $start.WorkingDirectory=$root
    $start.CreateNoWindow=$true
    $start.UseShellExecute=$false
    $start.RedirectStandardInput=$true
    $start.RedirectStandardOutput=$true
    $start.StandardInputEncoding=[Text.UTF8Encoding]::new($false)
    $start.StandardOutputEncoding=$start.StandardInputEncoding
    foreach ($arg in '--live','--bridge',$bridge) { $start.ArgumentList.Add($arg) }
    $server=[Diagnostics.Process]::Start($start)
    Start-Sleep -Seconds 3
    $null=Invoke-MemoryRpc project_open @{path=$fixture}
    $null=Invoke-MemoryRpc video_open @{path=$movie}
    $null=Invoke-MemoryRpc audio_open @{path=$movie}
    $video = Invoke-MemoryRpc video_player @{action="status"}
    $seekSpan = $video.duration_ms - 900
    if ($seekSpan -lt 100) {throw "Need at least one second of video"}
    $wait=[Diagnostics.Stopwatch]::StartNew()
    while (!(Get-Waveform 1600)) {
        if ($wait.Elapsed.TotalSeconds -gt 20) {throw 'Incomplete waveform after 20s'}
        Start-Sleep -Milliseconds 120
    }
    for ($i=0; $i -lt $Warmup; $i++) { Invoke-MemoryCycle $i }
    $base=Get-BudgetSample
    Write-Host "Warmup $Warmup cycles. Private MiB: editor $(Format-Memory $base.Editor), server $(Format-Memory $base.Server)"
    for ($i=1; $i -le $Cycles; $i++) {
        Invoke-MemoryCycle ($Warmup+$i-1)
        if ($i % 10 -eq 0) {
            $sample=Get-BudgetSample
            Write-Host "Cycle $i. Private MiB: editor $(Format-Memory $sample.Editor), server $(Format-Memory $sample.Server)"
        }
    }
    Start-Sleep -Milliseconds 400
    $last=Get-BudgetSample
    $editorGrowth=$last.Editor-$base.Editor
    $serverGrowth=$last.Server-$base.Server
    $null=Invoke-MemoryRpc project_close
    Start-Sleep -Milliseconds 300
    $closed=Get-BudgetSample
    $meter.Latencies.Sort()
    $report = [ordered]@{
        cycles=$Cycles; warmup=$Warmup; rpc=$meter.Rpc; images=$meter.Jpeg; waveforms=$meter.Wave
        editorMiB=@(Format-Memory $base.Editor; Format-Memory $last.Editor)
        serverMiB=@(Format-Memory $base.Server; Format-Memory $last.Server)
        editorGrowthMiB=Format-Memory $editorGrowth; serverGrowthMiB=Format-Memory $serverGrowth
        sampledPeaksMiB=@(Format-Memory $meter.PeakEditor; Format-Memory $meter.PeakServer)
        afterCloseMiB=@(Format-Memory $closed.Editor; Format-Memory $closed.Server)
        editorHandles=@($base.Handles,$last.Handles)
        nonOpenP95ms=[math]::Round($meter.Latencies[[math]::Ceiling($meter.Latencies.Count*0.95)-1],1)
        nonOpenMaxMs=[math]::Round($meter.MaxMs,1); slowest=$meter.Slow
    }
    $report | ConvertTo-Json -Compress
    if ($editorGrowth -gt $MaxEditorGrowthMiB*1MB -or $serverGrowth -gt $MaxServerGrowthMiB*1MB) {throw 'Private memory growth exceeds budget'}
    if (@(Get-ChildItem -LiteralPath $bridge -File).Count) {throw 'Pending IPC files remain'}
    $server.StandardInput.Close()
    if (!$server.WaitForExit(5000) -or $server.ExitCode -ne 0) {throw 'MCP server did not stop on EOF'}
    Write-Output 'PASS'
} finally {
    foreach ($p in @($server,$editor)) {
        if ($null -ne $p) {
            if (!$p.HasExited) { $p.Kill(); $p.WaitForExit() }
            $p.Dispose()
        }
    }
    if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log -Tail 6 }
    if (!$KeepProfile -and (Test-Path -LiteralPath $root)) {
        $resolved=(Resolve-Path -LiteralPath $root).Path
        $temp=(Resolve-Path -LiteralPath ([IO.Path]::GetTempPath())).Path
        if ((Split-Path -Parent $resolved) -eq $temp.TrimEnd('\') -and (Split-Path -Leaf $resolved) -match '^kadr-memory-[0-9a-f]{32}$') {
            Remove-Item -LiteralPath $resolved -Recurse -Force
        }
    }
}
