# Build kadr-studio with --features smoke as test-studio.exe first.
param([string]$Bundle,[string]$Media,[int]$Width=1280,[int]$Height=720)
$ErrorActionPreference='Stop'
$root=Join-Path $env:TEMP ('ak-studio-'+[guid]::NewGuid().ToString('N'))
$bridge=Join-Path $root 'bridge'
$profile=Join-Path $root 'Aegisub'
New-Item -ItemType Directory -Path $profile,$bridge | Out-Null
Write-Output $root
Copy-Item "$Bundle\Aegisub\*.dll","$Bundle\Aegisub\aegisub.exe" $profile
Copy-Item "$Bundle\Aegisub\automation" $profile -Recurse
Copy-Item "$PSScriptRoot\config.json" $profile
Copy-Item "$Bundle\aegisub-kadr.exe","$Bundle\test-studio.exe" $root
Copy-Item "$Bundle\whisper-cli.exe","$Bundle\ggml-tiny-q5_1.bin","$Bundle\ggml-silero-v6.2.0.bin" $root
$lines=Get-Content "$PSScriptRoot\..\tests\demo.ass" -Encoding utf8
$lines[-1]='Dialogue: 0,0:00:00.00,0:00:01.40,Default,,0,0,0,,Над городом рассвет'
$lines+='Dialogue: 0,0:00:01.40,0:00:02.00,Default,,0,0,0,,Пора в путь.'
$lines+="Dialogue: 0,0:00:02.30,0:00:04.25,Default,,0,0,0,,Тропа уходит за перевал."
$lines+="Dialogue: 0,0:00:04.45,0:00:06.60,Default,,0,0,0,,Успеем до заката?"
$lines+="Dialogue: 0,0:00:06.90,0:00:09.10,Default,,0,0,0,,Если выйдем сейчас."
$lines+="Dialogue: 0,0:00:09.25,0:00:10.50,Default,,0,0,0,,Идём!"
$lines|Set-Content "$root\утро.ass" -Encoding utf8
Copy-Item -LiteralPath $Media -Destination "$root\утро.mkv"
$orig=$env:KADR_BRIDGE
$priorW=$env:KADR_TEST_WIDTH; $priorH=$env:KADR_TEST_HEIGHT
$env:KADR_TEST_WIDTH=$Width;$env:KADR_TEST_HEIGHT=$Height
try{
 $env:KADR_BRIDGE=$bridge
 $shot="$root\studio.jpg"
 $studio=Start-Process "$root\test-studio.exe" -WindowStyle Hidden -WorkingDirectory $root -ArgumentList ('"'+$root+'\утро.ass" "'+$root+'\утро.mkv" "'+$shot+'"') -PassThru -RedirectStandardError "$root\studio.log"
 if (!$studio.WaitForExit(80000)){throw 'Studio timeout'}
 if ($studio.ExitCode -ne 0 -or !(Test-Path $shot) -or !(Test-Path "$shot.ass") -or !(Get-Content "$shot.ass" -Raw).Contains('Тест Studio')){throw "Failed with code $($studio.ExitCode)"}
 if (!(Get-Content "$shot.srt" -Raw).Contains("-->")) {throw "Missing Whisper SRT"}
 if (Get-Process -Name aegisub -ErrorAction SilentlyContinue | Where-Object Path -eq "$profile\aegisub.exe"){Start-Sleep -Seconds 2; if (Get-Process -Name aegisub -ErrorAction SilentlyContinue | Where-Object Path -eq "$profile\aegisub.exe"){throw "Aegisub stayed open"}}
 Write-Output "PASS $shot"
}finally{
 $env:KADR_BRIDGE=$orig
 $env:KADR_TEST_WIDTH=$priorW;$env:KADR_TEST_HEIGHT=$priorH
 $editor=Get-Process -Name aegisub -ErrorAction SilentlyContinue | Where-Object Path -eq "$profile\aegisub.exe"
 foreach($p in @($studio,$editor)){if($p -and !$p.HasExited){$p.Kill();$p.WaitForExit()}}
 Get-Content "$root\studio.log" -Tail 10 -ErrorAction SilentlyContinue
}
