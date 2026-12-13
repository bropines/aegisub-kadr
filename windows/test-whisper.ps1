#Requires -Version 7.0
# Real stdio check. Use samples/jfk.wav from ggml-org/whisper.cpp.
# No editor or active project is required. All test output stays in an isolated folder.
[CmdletBinding()]
param(
    [string]$Bundle = (Join-Path $PSScriptRoot '..\outputs\aegisub-kadr-0.8.0-windows-x64'),
    [Parameter(Mandatory)][string]$Wav,
    [string]$Model,
    [string]$Expect = 'Americans',
    [string]$Language = "en",
    [ValidateSet('auto','cpu','vulkan')][string]$Backend = 'auto',
    [ValidateRange(0,255)][int]$GpuDevice = 0,
    [switch]$CheckFallback,
    [switch]$CheckTimeout
)
$ErrorActionPreference = 'Stop'
$Bundle = (Resolve-Path -LiteralPath $Bundle).Path
$server = Join-Path $Bundle 'aegisub-kadr.exe'
$customModel = [bool]$Model
if (!$Model) { $Model = Join-Path $Bundle 'ggml-tiny-q5_1.bin' }
$Model = (Resolve-Path -LiteralPath $Model).Path
$Wav = (Resolve-Path -LiteralPath $Wav).Path
foreach ($file in $server,(Join-Path $Bundle 'whisper-cli.exe')) {
    if (!(Test-Path -LiteralPath $file -PathType Leaf)) { throw "Missing $file" }
}

$folder = Join-Path ([IO.Path]::GetTempPath()) ('Kadr Whisper ' + [guid]::NewGuid().ToString('N'))
[IO.Directory]::CreateDirectory($folder) | Out-Null
$inputWav = Join-Path $folder 'пробная запись.wav'
$target = Join-Path $folder 'проверка.srt'
Copy-Item -LiteralPath $Wav -Destination $inputWav
Write-Host "Test folder $folder"

$start = [Diagnostics.ProcessStartInfo]::new()
$start.FileName = $server
$start.WorkingDirectory = $folder
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.RedirectStandardInput = $true
$start.RedirectStandardOutput = $true
$start.StandardInputEncoding = [Text.UTF8Encoding]::new($false)
$start.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
$start.Environment.Remove('KADR_WHISPER_CLI') | Out-Null
$start.ArgumentList.Add('--live')
$start.ArgumentList.Add('--bridge')
$start.ArgumentList.Add($folder)
$proc = [Diagnostics.Process]::Start($start)

function Invoke-WhisperTestRequest([string]$Id,[string]$Method,[hashtable]$Parameters) {
    $request = @{jsonrpc='2.0';method=$Method;params=$Parameters}
    if ($Id) { $request.id = $Id }
    $proc.StandardInput.WriteLine(($request | ConvertTo-Json -Compress -Depth 10))
    if (!$Id) { return }
    $line = $proc.StandardOutput.ReadLineAsync()
    if (!$line.Wait(135000)) { throw "Timeout for $Id" }
    if (!$line.Result) { throw "Unexpected EOF for $Id" }
    $reply = ConvertFrom-Json -InputObject $line.Result
    if ($reply.jsonrpc -ne '2.0' -or $reply.id -cne $Id -or $reply.error -or !$reply.result) {
        throw "Invalid JSON-RPC response for $Id $($line.Result)"
    }
    return $reply.result
}

try {
    $init = Invoke-WhisperTestRequest 'init' 'initialize' @{
        protocolVersion='2025-11-25'
        capabilities=@{}
        clientInfo=@{name='kadr-whisper-smoke';version='1'}
    }
    if (!$init.protocolVersion) { throw 'No MCP protocol version negotiated' }
    Invoke-WhisperTestRequest '' 'notifications/initialized' @{}
    $list = Invoke-WhisperTestRequest 'list' 'tools/list' @{}
    if ($list.tools.name -notcontains 'whisper_transcribe') { throw 'Missing whisper_transcribe' }
    $params = @{
        name='whisper_transcribe'
        arguments=@{wav_path=$inputWav;output_path=$target;language=$Language;threads=2;timeout_sec=120}
    }
    $params.arguments.backend = $Backend.ToLowerInvariant()
    $params.arguments.gpu_device = $GpuDevice
    if ($customModel) { $params.arguments.model_path = $Model }
    $reply = Invoke-WhisperTestRequest 'run' 'tools/call' $params
    if ($reply.isError) { throw $reply.content[0].text }
    $data = ConvertFrom-Json -InputObject $reply.content[0].text
    if ($data.backend -notin @('cpu','vulkan') -or ($Backend -ne 'auto' -and $data.backend -ne $Backend)) {
        throw "Unexpected backend $($data.backend)"
    }
    if (($data.backend -eq 'vulkan') -ne [bool]$data.device) { throw 'Unexpected GPU confirmation' }
    if (($Backend -eq 'auto' -and $data.backend -eq 'cpu') -ne [bool]$data.fallback_reason) {
        throw "Unexpected fallback reason $($data.fallback_reason)"
    }
    Write-Host "Backend $($data.backend) GPU $($data.device) fallback $($data.fallback_reason)"
    if ($data.model_path -ne $Model) { throw "Unexpected model path $($data.model_path)" }
    if ($data.output_path -cne $target -or $data.duration_ms -le 0 -or $data.srt -notmatch '\d{2}:\d{2}:\d{2},\d{3} --> ') {
        throw 'Missing output path, duration or SRT timecode'
    }
    if ($Expect -and $data.srt -notmatch [regex]::Escape($Expect)) {
        throw "Expected phrase missing $Expect"
    }
    $saved = [IO.File]::ReadAllText($target)
    if ($saved -cne $data.srt) { throw 'RPC text differs from saved SRT' }
    $retry = Invoke-WhisperTestRequest 'repeat' 'tools/call' $params
    if (!$retry.isError -or $retry.content[0].text -notmatch 'already exists' -or [IO.File]::ReadAllText($target) -cne $saved) {
        throw 'Existing SRT not protected'
    }
    $params.arguments.Remove('output_path')
    $params.arguments.gpu_device = 256
    $invalidGpu = Invoke-WhisperTestRequest 'invalid-gpu' 'tools/call' $params
    if (!$invalidGpu.isError -or $invalidGpu.content[0].text -notmatch 'gpu_device') { throw 'Invalid GPU index accepted' }
    if ($CheckFallback) {
        # The test host must have fewer than 256 Vulkan GPUs.
        $params.arguments.backend = 'vulkan'
        $params.arguments.gpu_device = 255
        $probe = Join-Path $folder 'fallback.srt'
        $params.arguments.output_path = $probe
        $strict = Invoke-WhisperTestRequest 'strict-gpu' 'tools/call' $params
        if (!$strict.isError -or $strict.content[0].text -notmatch 'Vulkan' -or (Test-Path -LiteralPath $probe)) {
            throw 'Vulkan failure must not publish the CPU result in strict mode'
        }
        $params.arguments.backend = 'auto'
        $auto = Invoke-WhisperTestRequest 'fallback' 'tools/call' $params
        if ($auto.isError) { throw $auto.content[0].text }
        $result = ConvertFrom-Json -InputObject $auto.content[0].text
        if ($result.backend -ne 'cpu' -or $result.device -or !$result.fallback_reason -or [IO.File]::ReadAllText($probe) -cne $result.srt) {
            throw 'Expected a separate CPU retry and matching SRT'
        }
        Write-Host "Fallback passed $($result.fallback_reason)"
        $params.arguments.Remove('output_path')
    }
    $params.arguments.backend = 'cpu'
    $params.arguments.gpu_device = 0
    $params.arguments.threads = 0
    $invalid = Invoke-WhisperTestRequest 'invalid' 'tools/call' $params
    if (!$invalid.isError -or $invalid.content[0].text -notmatch 'threads') { throw 'Invalid thread count accepted' }
    if ($CheckTimeout) {
        $params.arguments.threads = 1
        $params.arguments.timeout_sec = 1
        $timeoutTarget = Join-Path $folder "timeout.srt"
        $params.arguments.output_path = $timeoutTarget
        $expired = Invoke-WhisperTestRequest "deadline" "tools/call" $params
        if (!$expired.isError -or $expired.content[0].text -notmatch "timed out" -or (Test-Path -LiteralPath $timeoutTarget)) {
            throw "Expected timeout without output. Use a longer fixture if transcription finished within one second."
        }
        $null = Invoke-WhisperTestRequest "ping" "ping" @{}
    }
    $proc.StandardInput.Close()
    if (!$proc.WaitForExit(5000) -or $proc.ExitCode -ne 0) { throw 'Unexpected server exit' }
    Write-Output "PASS $($init.serverInfo.name) $($init.serverInfo.version), $($data.duration_ms) ms of audio, protected SRT $target"
} finally {
    if (!$proc.HasExited) { $proc.Kill($true); $proc.WaitForExit() }
    $proc.Dispose()
}
