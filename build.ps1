[CmdletBinding()]
param(
    [string]$Distro = 'qtbuild',
    [switch]$Native,
    [switch]$InstallPlugin,
    [string]$Bridge = (Join-Path $env:APPDATA 'Aegisub')
)
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
try {
    if ($Native) {
        & cargo test
        if ($LASTEXITCODE) { throw 'cargo test failed' }
        & cargo build --release
        if ($LASTEXITCODE) { throw 'cargo build failed' }
        $command = (Resolve-Path .\target\release\aegisub-kadr.exe).Path
        $parameters = @('--bridge',$Bridge)
        & "$PSScriptRoot\smoke.ps1"
    } else {
        & wsl.exe -d $Distro --exec bash ./build.sh
        if ($LASTEXITCODE) { throw "WSL build failed in $Distro" }
        $linuxRoot = (& wsl.exe -d $Distro --exec pwd | Select-Object -Last 1).Trim()
        $command = 'wsl.exe'
        $parameters = @('-d',$Distro,'--exec',"$linuxRoot/target/release/aegisub-kadr",'--bridge',$Bridge)
        & "$PSScriptRoot\smoke.ps1" -Wsl -Distro $Distro
    }
    if ($InstallPlugin) {
        $autoload = Join-Path $Bridge 'automation\autoload'
        New-Item -ItemType Directory -Force -Path $autoload | Out-Null
        $dest = Join-Path $autoload 'kadr.lua'
        if (Test-Path -LiteralPath $dest) {
            Copy-Item -LiteralPath $dest -Destination "$dest.$(Get-Date -Format yyyyMMddHHmmss).bak" -ErrorAction Stop
        }
        Copy-Item -LiteralPath .\automation\kadr.lua -Destination $dest
        Write-Host "Installed $dest. Restart Aegisub."
    }
    $toml = "[mcp_servers.aegisub-kadr]" + [Environment]::NewLine + "command = " + (ConvertTo-Json -InputObject $command -Compress) + [Environment]::NewLine + "args = " + (ConvertTo-Json -InputObject $parameters -Compress)
    [IO.File]::WriteAllText("$PSScriptRoot\kadr.toml",$toml,[Text.UTF8Encoding]::new($false))
    Write-Host $toml
} finally {
    Pop-Location
}
