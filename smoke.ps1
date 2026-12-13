# Windows PowerShell 5.1. Run .\smoke.ps1 or .\smoke.ps1 -Wsl after a release build.
[CmdletBinding()]
param(
    [string]$Server = 'target\release\aegisub-kadr.exe',
    [switch]$Wsl,
    [ValidatePattern('^[a-zA-Z0-9._-]+$')][string]$Distro = 'qtbuild',
    [switch]$ExternalFFmpeg
)
$ErrorActionPreference = 'Stop'
$encoding = [Text.UTF8Encoding]::new($false)
$bridge = 'work/kadr-smoke-' + [Guid]::NewGuid().ToString('N')
$directory = Join-Path $PSScriptRoot $bridge
$fixture = @'
[Script Info]
ScriptType: v4.00+
PlayResX: 1280
PlayResY: 720
ScaledBorderAndShadow: yes

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Arial,40,&H00FFFFFF,&H000000FF,&H00000000,&H80000000,0,0,0,0,100,100,0,0,1,2,1,2,20,20,35,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:00.00,0:00:02.00,Default,,0,0,0,,Original
'@
[IO.Directory]::CreateDirectory($directory) | Out-Null
[IO.File]::WriteAllText("$directory/kadr-source.ass", $fixture.Replace("`r","") + "`n", $encoding)
[IO.File]::WriteAllText("$directory/kadr-context.json", '{"revision":"demo","selection":[1],"active":1,"time_ms":300,"frame_file":"kadr-frame.bmp"}', $encoding)
[IO.File]::WriteAllText("$directory/kadr-result.rev", '', $encoding)
Add-Type -AssemblyName System.Drawing
$bitmap = [Drawing.Bitmap]::new(320,180,[Drawing.Imaging.PixelFormat]::Format24bppRgb)
try {
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.Clear([Drawing.Color]::DarkBlue)
        $graphics.FillRectangle([Drawing.Brushes]::Gold, 80, 45, 160, 90)
    } finally { $graphics.Dispose() }
    $bitmap.Save("$directory/kadr-frame.bmp", [Drawing.Imaging.ImageFormat]::Bmp)
} finally { $bitmap.Dispose() }

$start = [Diagnostics.ProcessStartInfo]::new()
$start.WorkingDirectory = $PSScriptRoot
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.RedirectStandardInput = $true
$start.RedirectStandardOutput = $true
$start.StandardOutputEncoding = $encoding
if ($Wsl) {
    $start.FileName = 'wsl.exe'
    $start.Arguments = "-d $Distro --exec ./target/release/aegisub-kadr --bridge $bridge"
} else {
    if (![IO.Path]::IsPathRooted($Server)) { $Server = Join-Path $PSScriptRoot $Server }
    $start.FileName = (Resolve-Path -LiteralPath $Server).Path
    $start.Arguments = "--bridge $bridge"
}
if ($ExternalFFmpeg) { $start.Arguments += ' --external-ffmpeg' }

function Invoke-KadrRpc([int]$Id, [string]$Method, [hashtable]$Parameters) {
    $request = @{jsonrpc='2.0'; method=$Method; params=$Parameters}
    if ($Id) { $request.id = $Id }
    $writer.WriteLine(($request | ConvertTo-Json -Compress -Depth 16))
    if (!$Id) { return }
    $read = $process.StandardOutput.ReadLineAsync()
    if (!$read.Wait(45000)) { throw "Timeout for $Method $($Parameters.name)" }
    if (!$read.Result) { throw "Unexpected EOF for $Method $($Parameters.name)" }
    $reply = $read.Result | ConvertFrom-Json
    if ($reply.jsonrpc -ne '2.0' -or $reply.id -ne $Id) { throw "Invalid reply to request $Id" }
    if ($reply.error) { throw "RPC failure for $Method : $($reply.error.message)" }
    if ($null -eq $reply.result) { throw "No result for $Method" }
    if ($reply.result.isError) { throw "$($Parameters.name) failed: $($reply.result.content.text)" }
    return $reply.result
}

$process = [Diagnostics.Process]::Start($start)
try {
    $writer = [IO.StreamWriter]::new($process.StandardInput.BaseStream, $encoding)
    $writer.AutoFlush = $true
    $writer.NewLine = "`n"
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $hello = Invoke-KadrRpc 1 'initialize' @{
        protocolVersion='2025-06-18'; capabilities=@{}; clientInfo=@{name='kadr-smoke';version='1.0'}
    }
    if (!$hello.protocolVersion) { throw 'No MCP protocol version negotiated' }
    Invoke-KadrRpc 0 'notifications/initialized' @{}
    $list = Invoke-KadrRpc 2 'tools/list' @{}
    foreach ($tool in 'project_pull','ass_style','ass_edit','video_frames','project_publish') {
        if ($list.tools.name -notcontains $tool) { throw "Missing tool $tool" }
    }
    $null = Invoke-KadrRpc 3 'tools/call' @{name='project_pull'; arguments=@{}}
    $null = Invoke-KadrRpc 4 'tools/call' @{name='ass_style'; arguments=@{
        name='Title'; base='Default'; fields=@{Fontsize=55}
    }}
    $null = Invoke-KadrRpc 5 'tools/call' @{name='ass_edit'; arguments=@{
        edits=@(@{id=1; text='Hello!'; style='Title'})
    }}
    $frameArgs = @{}
    if ($ExternalFFmpeg) { $frameArgs = @{times_ms=@(300); mode='both'; width=640} }
    $frameClock = [Diagnostics.Stopwatch]::StartNew()
    $frames = Invoke-KadrRpc 6 'tools/call' @{name='video_frames'; arguments=$frameArgs}
    $frameClock.Stop()
    $images = @($frames.content | Where-Object { $_.type -eq 'image' })
    $expected = if ($ExternalFFmpeg) { 2 } else { 1 }
    if ($images.Count -ne $expected) { throw "Expected $expected JPEG image(s), got $($images.Count)" }
    foreach ($image in $images) {
        $bytes = [Convert]::FromBase64String($image.data)
        if ($image.mimeType -ne 'image/jpeg' -or $bytes.Length -lt 100 -or
            $bytes[0] -ne 255 -or $bytes[1] -ne 216 -or $bytes[-2] -ne 255 -or $bytes[-1] -ne 217) {
            throw 'Malformed JPEG result'
        }
    }
    if ($ExternalFFmpeg -and $images[0].data -ceq $images[1].data) { throw 'ASS did not change the preview' }
    $null = Invoke-KadrRpc 7 'tools/call' @{name='project_publish'; arguments=@{}}
    $result = [IO.File]::ReadAllText("$directory/kadr-result.ass")
    if ([IO.File]::ReadAllText("$directory/kadr-result.rev").Trim() -cne 'demo') { throw 'Revision mismatch' }
    if ($result -cnotmatch '(?m)^Style: *Title,Arial,55(?:\.0+)?,') { throw 'Style not published' }
    if ($result -cnotmatch '(?m)^Dialogue: [^,]*,[^,]*,[^,]*,Title,.*?,Hello!\r?$') { throw 'Line edit not published' }
    $writer.Close()
    if (!$process.WaitForExit(10000)) { throw 'Server did not stop on EOF' }
    if ($process.ExitCode -ne 0) { throw "Server exited with code $($process.ExitCode)" }
    Write-Output "PASS: MCP + ASS + $expected JPEG(s). Frame RPC $($frameClock.ElapsedMilliseconds) ms, total $($clock.ElapsedMilliseconds) ms. Files: $directory"
} finally {
    if (!$process.HasExited) { $process.Kill() }
    $process.Dispose()
}
