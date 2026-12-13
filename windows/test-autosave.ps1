# PowerShell 7. Use a disposable portable profile. Only the test process is stopped.
param(
    [string]$Bundle = "$PSScriptRoot\..\outputs\aegisub-kadr-0.7.0-windows-x64",
    [switch]$TestRetry
)
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:TEMP ('ak-autosave-' + [guid]::NewGuid().ToString('N'))
$bridge = Join-Path $root 'bridge'
$log = Join-Path $root 'editor.log'
$backups = Join-Path $root 'autosave'
$fixture = Join-Path $root 'эпизод.ass'
$original = $env:KADR_BRIDGE
New-Item -ItemType Directory -Path $bridge -Force | Out-Null
Copy-Item "$Bundle\Aegisub\*.dll","$Bundle\Aegisub\aegisub.exe" $root
Copy-Item "$Bundle\Aegisub\automation" $root -Recurse
Copy-Item "$PSScriptRoot\..\tests\demo.ass" $fixture
Set-Content "$root\config.json" '{"App":{"Language":"en_US","First Start":false,"Auto":{"Save":true,"Save Every Seconds":2,"Backup":false,"Check For Updates":false,"Load Linked Files":0}}}' -Encoding utf8NoBOM
if ($TestRetry) { New-Item -ItemType File -Path $backups | Out-Null }
Write-Host "Test profile $root"
try {
    $env:KADR_BRIDGE = $bridge
    $editor = Start-Process "$root\aegisub.exe" -WindowStyle Hidden -WorkingDirectory $root -ArgumentList ('"' + $fixture + '"') -PassThru -RedirectStandardError $log
    Start-Sleep -Seconds 3
    $requests = foreach ($name in 'project_pull','ass_edit','project_publish') {
        $params = @{}
        if ($name -eq 'ass_edit') { $params.edits = @(@{id=1;segments=@('Regression','test')}) }
        @{jsonrpc='2.0';id=1;method='tools/call';params=@{name=$name;arguments=$params}} | ConvertTo-Json -Compress -Depth 7
    }
    $replies = @($requests | & "$Bundle\aegisub-kadr.exe" --live --bridge $bridge | ForEach-Object { ConvertFrom-Json $_ })
    if ($replies.Count -ne 3 -or ($replies[-1].result.content[0].text | ConvertFrom-Json).applied -ne $true) {
        throw 'Editor did not confirm publication'
    }
    if ($TestRetry) {
        $until = [datetime]::UtcNow.AddSeconds(10)
        while (!(Select-String -LiteralPath $log -Pattern 'Autosave failed' -Quiet)) {
            if ($editor.HasExited -or [datetime]::UtcNow -gt $until) { throw 'Expected a nonfatal autosave failure' }
            Start-Sleep -Milliseconds 250
        }
        Rename-Item -LiteralPath $backups -NewName 'temporary-blocker'
    }
    $until = [datetime]::UtcNow.AddSeconds(10)
    do {
        Start-Sleep -Milliseconds 300
        if ($editor.HasExited) { throw "Editor exited with code $($editor.ExitCode)" }
        $file = Get-ChildItem -LiteralPath $backups -Filter 'эпизод.ass.*.AUTOSAVE.ass' -ErrorAction SilentlyContinue | Select-Object -First 1
    } until ($file -or [datetime]::UtcNow -gt $until)
    if (!$file -or !(Get-Content $file.FullName -Raw).Contains('{\i1}Regression\Ntest{\i0}')) {throw 'Expected translated autosave with tags'}
    if ((Get-Content $fixture -Raw).Contains('Regression')) {throw 'Overwrote original file'}
    Write-Output "PASS $($file.Name)"
} finally {
    $env:KADR_BRIDGE = $original
    if ($editor -and !$editor.HasExited) { $editor.Kill(); $editor.WaitForExit() }
    if (Test-Path $log) { Get-Content $log -Tail 6 }
}
