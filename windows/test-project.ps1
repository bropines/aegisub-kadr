# PowerShell 7. Use a disposable portable profile. Only the test process is stopped.
param(
    [string]$Bundle = "$PSScriptRoot\..\outputs\aegisub-kadr-0.5.0-windows-x64",
    [Parameter(Mandatory)][string]$Media
)
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:TEMP ('ak-project-' + [guid]::NewGuid().ToString('N'))
$bridge = Join-Path $root 'bridge'
$log = Join-Path $root 'editor.log'
$copy = Join-Path $root "копия.ass"
$fixture = Join-Path $root 'эпизод.ass'
$original = $env:KADR_BRIDGE
New-Item -ItemType Directory -Path $bridge -Force | Out-Null
Copy-Item "$Bundle\Aegisub\*.dll","$Bundle\Aegisub\aegisub.exe" $root
Copy-Item "$Bundle\Aegisub\automation" $root -Recurse
Copy-Item "$PSScriptRoot\..\tests\demo.ass" $fixture
Set-Content "$root\config.json" '{"Video":{"Untagged Matrix Warning":false,"No YCbCr Matrix in Script":0,"YCbCr Matrix Mismatch":0,"No LayoutRes in Script":0,"LayoutRes Mismatch":0},"App":{"Language":"en_US","First Start":false,"Auto":{"Save":false,"Save Every Seconds":2,"Backup":false,"Check For Updates":false,"Load Linked Files":0}}}' -Encoding utf8NoBOM
# Media fixture with 17s of 440Hz audio and 1280x720 video.
Copy-Item -LiteralPath $Media -Destination "$root\ролик.mkv"
Write-Host "Test profile $root"
try {
    $env:KADR_BRIDGE = $bridge
    $editor = Start-Process "$root\aegisub.exe" -WindowStyle Hidden -WorkingDirectory $root -PassThru -RedirectStandardError $log
    Start-Sleep -Seconds 3
    function New-Call($name,$arguments=@{}) {
        @{jsonrpc='2.0';id=$name;method='tools/call';params=@{name=$name;arguments=$arguments}} | ConvertTo-Json -Compress -Depth 7
    }
    $requests = @(
        New-Call project_open @{path=$fixture}
        New-Call video_open @{path="$root\ролик.mkv"}
        New-Call audio_open @{path="$root\ролик.mkv"}
        New-Call video_player @{action="step";frames=1;image=$true}
        New-Call audio_waveform @{bins=64}
        New-Call audio_export @{path="$root\звук.wav"}
        New-Call audio_export @{path="$root\clip.wav";start_ms=500;end_ms=1500}
        New-Call audio_export @{path="$root\clip.wav"}
        New-Call ass_edit @{edits=@(@{id=1;segments=@('Regression','test')})}
        New-Call project_new
        New-Call project_publish
        New-Call project_close
        New-Call project_save_as @{path=$fixture}
        New-Call project_save_as @{path=$copy}
        New-Call project_save
        New-Call project_new
        New-Call project_close
    )
    $i=0
    $expected=@{7='new absolute';9='Unpublished';11='Unsaved';12='Destination exists'}
    $requests | & "$Bundle\aegisub-kadr.exe" --live --bridge $bridge | ForEach-Object {
        $reply=ConvertFrom-Json $_
        $text=$reply.result.content[0].text
        if ($i -eq 3 -and (($text|ConvertFrom-Json).frame -ne 1 -or $reply.result.content[1].mimeType -ne "image/jpeg")) { throw "Player failed" }
        if ($i -eq 4 -and ($text|ConvertFrom-Json).peaks.Count -ne 64) { throw "Waveform failed" }
        Write-Host "$i $($reply.id) $($text.Substring(0,[Math]::Min(115,$text.Length)))"
        if ($expected.ContainsKey($i)) {
            if (!$reply.result.isError -or $text -notmatch $expected[$i]) { throw "Missing guard $i" }
        } elseif ($reply.result.isError -or !$reply.result) { throw "Request $i failed" }
        $i++
    }
    if ($i -ne $requests.Count -or $editor.HasExited) { throw 'Editor or bridge stopped' }
    if (!(Get-Content $copy -Raw).Contains('Regression') -or (Get-Content $fixture -Raw).Contains('Regression')) {throw 'Bad save'}
    if ((Get-Item "$root\clip.wav").Length -ne 32044 -or (Get-Item "$root\звук.wav").Length -ne 544044) {throw 'Bad WAV length'}
    Write-Output 'PASS'
} finally {
    $env:KADR_BRIDGE = $original
    if ($editor -and !$editor.HasExited) { $editor.Kill(); $editor.WaitForExit() }
    if (Test-Path $log) { Get-Content $log -Tail 6 }
}
