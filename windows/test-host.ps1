#requires -Version 7.0
# pwsh -STA -NoProfile -File windows/test-host.ps1
# WinForms stands in for Studio. Only the test processes use this portable profile.
[CmdletBinding()]
param(
    [string]$Bundle="$PSScriptRoot\..\outputs\aegisub-kadr-0.8.0-windows-x64",
    [string]$EditorExe="$Bundle\Aegisub\aegisub.exe",
    [string]$Media="$PSScriptRoot\..\work\kadr-project\studio.mkv",
    [string]$ServerExe="$Bundle\aegisub-kadr.exe",
    [int]$Width=1280,[int]$Height=720,
    [switch]$SharedPixels
)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Windows.Forms
if (!('KadrHostWin' -as [type])) {
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class KadrHostWin {
    [StructLayout(LayoutKind.Sequential)] public struct Point {public int x,y;}
    [StructLayout(LayoutKind.Sequential)] public struct Bounds {public int left,top,right,bottom;}
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetParent(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern IntPtr GetMenu(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32.dll")] public static extern int GetWindowLongW(IntPtr hwnd,int index);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hwnd,out Bounds rect);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr hwnd,out Bounds rect);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr hwnd,ref Point point);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd,out uint pid);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern bool SetPropW(IntPtr hwnd,string key,IntPtr data);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr GetPropW(IntPtr hwnd,string key);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] public static extern IntPtr RemovePropW(IntPtr hwnd,string key);
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hwnd,uint msg,IntPtr w,IntPtr l);
    [DllImport("user32.dll")] static extern bool EnumThreadWindows(uint tid,EnumFunc cb,IntPtr data);
    [DllImport("user32.dll",CharSet=CharSet.Unicode)] static extern int GetClassNameW(IntPtr hwnd,StringBuilder buf,int limit);
    delegate bool EnumFunc(IntPtr hwnd,IntPtr data);
    public static IntPtr SaveQuestion(IntPtr child) {
        uint pid;
        var tid=GetWindowThreadProcessId(child,out pid);
        var found=IntPtr.Zero;
        EnumThreadWindows(tid,(win,unused)=>{
            var s=new StringBuilder(128);
            GetClassNameW(win,s,128);
            if(s.ToString()=="#32770" && IsWindowVisible(win)) {found=win;return false;}
            return true;
        },IntPtr.Zero);
        return found;
    }
    public static bool Popup(IntPtr child) {
        uint pid;
        var tid=GetWindowThreadProcessId(child,out pid);
        bool found=false;
        EnumThreadWindows(tid,(window,data)=>{
            var s=new StringBuilder(128);
            GetClassNameW(window,s,s.Capacity);
            if(s.ToString()=="#32768" && IsWindowVisible(window)){found=true; return false;}
            return true;
        },IntPtr.Zero);
        return found;
    }
    public static int PidOf(IntPtr child){uint pid; GetWindowThreadProcessId(child,out pid); return (int)pid;}
    public static string Geometry(IntPtr host,IntPtr child) {
        Point origin=new Point();
        Bounds rc;
        if(!ClientToScreen(host,ref origin)||!GetWindowRect(child,out rc))return "missing";
        return string.Join(",",rc.left-origin.x,rc.top-origin.y,rc.right-rc.left,rc.bottom-rc.top);
    }
    public static string Expected(IntPtr host,int top) {
        Bounds rc; GetClientRect(host,out rc);
        return string.Join(",",0,top,rc.right,rc.bottom-top);
    }
}
"@
}
$root=Join-Path ([IO.Path]::GetTempPath()) ('kadr-host-'+[Guid]::NewGuid().ToString('N'))
$profile=Join-Path $root 'Aegisub'
$bridge=Join-Path $root 'bridge'
$fixture=Join-Path $root 'эпизод.ass'
$movie=Join-Path $root 'видео.mkv'
$log=Join-Path $root 'editor.log'
$editor=$null
$server=$null
$window=$null
$child=[IntPtr]::Zero
function Wait-HostState([string]$Purpose,[scriptblock]$Test,[int]$Timeout=6000) {
    $timer=[Diagnostics.Stopwatch]::StartNew()
    do {
        [Windows.Forms.Application]::DoEvents()
        if (& $Test) {return}
        if ($editor.HasExited) {throw "Aegisub exited during $Purpose with code $($editor.ExitCode)"}
        if ([KadrHostWin]::GetPropW($hwnd,'Kadr.Failed') -ne [IntPtr]::Zero) {throw "Engine command failed during $Purpose"}
        Start-Sleep -Milliseconds 10
    } while ($timer.ElapsedMilliseconds -lt $Timeout)
    throw "Timeout: $Purpose; visible=$([KadrHostWin]::IsWindowVisible($child)), parent=$([KadrHostWin]::GetParent($child)), geometry=$([KadrHostWin]::Geometry($hwnd,$child)), popup=$([KadrHostWin]::Popup($child))"
}
function Set-HostFlag([string]$Key,[int]$Value){
    if (![KadrHostWin]::SetPropW($hwnd,$Key,[IntPtr]$Value)) {throw "Cannot set $Key"}
}
function Invoke-HostCall([string]$Tool,[hashtable]$Parameters=@{}){
    $req=@{jsonrpc='2.0';id=$Tool;method='tools/call';params=@{name=$Tool;arguments=$Parameters}}
    $server.StandardInput.WriteLine(($req|ConvertTo-Json -Compress -Depth 9))
    $read=$server.StandardOutput.ReadLineAsync()
    Wait-HostState $Tool {$read.IsCompleted} 20000
    if (!$read.Result){throw "$Tool returned EOF"}
    $reply=ConvertFrom-Json -InputObject $read.Result
    if ($reply.id -ne $Tool -or $reply.error -or !$reply.result -or $reply.result.isError) {
        throw "$Tool failed: $($reply.error.message) $($reply.result.content[0].text)"
    }
    $data=ConvertFrom-Json -InputObject $reply.result.content[0].text
    if ($Parameters.image) {
        if ($SharedPixels) {
            if (!$data.mapping -or $data.width -ne $Width -or $data.height -ne $Height) {throw 'Incorrect shared frame size'}
            $map=[IO.MemoryMappedFiles.MemoryMappedFile]::OpenExisting($data.mapping,[IO.MemoryMappedFiles.MemoryMappedFileRights]::Read)
            try {
                $view=$map.CreateViewAccessor(0,$data.width*$data.height*4,[IO.MemoryMappedFiles.MemoryMappedFileAccess]::Read)
                try {
                    $sample=[byte[]]::new(65536)
                    if ($view.ReadArray(0,$sample,0,$sample.Length) -ne $sample.Length -or !($sample -gt 0).Count) {throw 'Missing pixels'}
                } finally { $view.Dispose() }
            } finally { $map.Dispose() }
        } elseif ($reply.result.content[1].mimeType -ne 'image/jpeg') {throw 'Missing MCP JPEG'}
    }
    $data
}
try {
    New-Item -ItemType Directory -Path $profile,$bridge | Out-Null
    Copy-Item "$Bundle\Aegisub\*.dll" $profile
    Copy-Item "$Bundle\Aegisub\automation" $profile -Recurse
    Copy-Item -LiteralPath $EditorExe -Destination "$profile\aegisub.exe"
    Copy-Item -LiteralPath $ServerExe -Destination "$root\aegisub-kadr.exe"
    Copy-Item "$PSScriptRoot\config.json" $profile
    Copy-Item "$PSScriptRoot\..\tests\demo.ass" $fixture
    Copy-Item -LiteralPath $Media -Destination $movie
    $window=[Windows.Forms.Form]::new()
    $window.Text='Kadr isolated host'
    $window.ShowInTaskbar=$false
    $window.StartPosition='Manual'
    # Make the parent visible to Win32 (required by IsWindowVisible), offscreen.
    $window.Location=[Drawing.Point]::new(-12000,-12000)
    $window.ClientSize=[Drawing.Size]::new(1340,860)
    $window.Show()
    [Windows.Forms.Application]::DoEvents()
    $hwnd=$window.Handle
    $original=$env:KADR_BRIDGE
    $previous=$env:KADR_STUDIO_HWND
    try {
        $env:KADR_BRIDGE=$bridge
        $env:KADR_STUDIO_HWND=$hwnd.ToInt64().ToString([cultureinfo]::InvariantCulture)
        $editor=Start-Process "$profile\aegisub.exe" -WindowStyle Hidden -WorkingDirectory $profile -PassThru -RedirectStandardError $log
    } finally { $env:KADR_BRIDGE=$original; $env:KADR_STUDIO_HWND=$previous }
    Wait-HostState 'editor registration' { [KadrHostWin]::GetPropW($hwnd,'Kadr.Editor') -ne [IntPtr]::Zero } 16000
    $child=[KadrHostWin]::GetPropW($hwnd,'Kadr.Editor')
    if ([KadrHostWin]::PidOf($child) -ne $editor.Id -or [KadrHostWin]::IsWindowVisible($child)) {throw 'Wrong or visible editor HWND'}
    $menu=[KadrHostWin]::GetMenu($child)
    Write-Host "Initial HWND $child hidden; HMENU $menu"
    $start=[Diagnostics.ProcessStartInfo]::new("$root\aegisub-kadr.exe")
    $start.WorkingDirectory=$root
    $start.CreateNoWindow=$true
    $start.UseShellExecute=$false
    $start.RedirectStandardInput=$true
    $start.RedirectStandardOutput=$true
    $start.StandardInputEncoding=[Text.UTF8Encoding]::new($false)
    $start.StandardOutputEncoding=$start.StandardInputEncoding
    foreach ($arg in '--live','--bridge',$bridge) { $start.ArgumentList.Add($arg) }
    if ($SharedPixels) { $start.Environment['KADR_STUDIO_HWND']=$hwnd.ToInt64().ToString([cultureinfo]::InvariantCulture) }
    else { $null=$start.Environment.Remove('KADR_STUDIO_HWND') }
    $server=[Diagnostics.Process]::Start($start)
    $null=Invoke-HostCall project_open @{path=$fixture}
    foreach($ext in 'ass','ssa','srt','ttxt','txt') {
        $export = Invoke-HostCall subtitle_export @{format=$ext}
        if (!$export.text -or $export.text -notmatch 'Hello') { throw "Missing $ext export text" }
        if ($ext -ne 'txt') {
            $import = Invoke-HostCall subtitle_import @{format=$ext;text=$export.text}
            if (!$import.imported) { throw "Empty $ext import" }
            $null=Invoke-HostCall project_discard
            $null=Invoke-HostCall project_pull
            $sample=Join-Path $root "converted.$ext"
            [IO.File]::WriteAllText($sample,$export.text,[Text.UTF8Encoding]::new($false))
            $null=Invoke-HostCall project_open @{path=$sample}
            $null=Invoke-HostCall project_open @{path=$fixture}
        }
        Write-Host "Format passed $ext"
    }
    $snapshot=(Invoke-HostCall video_open @{path=$movie}).snapshot
    if ($snapshot.studio_hwnd -ne $hwnd.ToInt64()) {throw 'Incorrect host identity'}
    if ($SharedPixels -and $snapshot.actions.Count -lt 100){throw 'Missing commands'}
    if (!$SharedPixels -and $snapshot.actions){throw 'Unexpected Studio data via MCP'}
    if ([KadrHostWin]::IsWindowVisible($child)) {throw 'Editor shown during project open'}
    if ($SharedPixels){
        $null=Invoke-HostCall project_preview @{enabled=$true}
        if (![KadrHostWin]::GetPropW($hwnd,'Kadr.Draft').ToInt64()){throw 'Missing Studio preview'}
        $draftFrame=Invoke-HostCall video_player @{action='status';image=$true}
        if (!$draftFrame.draft){throw 'Draft did not reach the Studio monitor'}
        $null=Invoke-HostCall project_preview @{enabled=$false}
        if ([KadrHostWin]::GetPropW($hwnd,'Kadr.Draft').ToInt64()){throw 'Preview still active'}
        Write-Host "Draft on Studio monitor $Width x $Height"
    }
    $seek=Invoke-HostCall video_player @{action='seek';time_ms=320;image=$true}
    $play=Invoke-HostCall video_player @{action='play'}
    Wait-HostState 'playback window' { $timer.ElapsedMilliseconds -ge 260 }
    $tick=Invoke-HostCall video_player @{action='status';image=$true}
    $pause=Invoke-HostCall video_player @{action='pause'}
    if (!$play.playing -or !$tick.playing -or $pause.playing -or $tick.frame -le $seek.frame) {throw 'Playback stalled'}
    Write-Host "Video frames $($seek.frame) -> $($tick.frame)"
    $window.ClientSize=[Drawing.Size]::new(1190,768)
    for ($i=0;$i -lt 40;$i++) {
        $window.ClientSize=[Drawing.Size]::new((990+10*$i),(660+3*$i))
        [Windows.Forms.Application]::DoEvents()
        if ([KadrHostWin]::IsWindowVisible($child) -or [KadrHostWin]::GetParent($child) -ne [IntPtr]::Zero){throw 'Hidden engine attached during resize'}
    }
    Set-HostFlag Kadr.Action 65535
    Wait-HostState 'full editor' {[KadrHostWin]::IsWindowVisible($child)}
    if ([KadrHostWin]::GetMenu($child) -ne $menu -or [KadrHostWin]::GetParent($child) -ne [IntPtr]::Zero){throw 'Editor lost native layout'}
    $null=[KadrHostWin]::PostMessageW($child,0x0010,[IntPtr]::Zero,[IntPtr]::Zero)
    Wait-HostState 'return from full editor' {![KadrHostWin]::IsWindowVisible($child) -and [KadrHostWin]::GetPropW($hwnd,'Kadr.Action') -eq [IntPtr]::Zero}
    $null=Invoke-HostCall ass_edit @{edits=@(@{id=1;raw=$true;text='Check cancellation'})}
    $null=Invoke-HostCall project_publish
    Set-HostFlag Kadr.Close 1
    Wait-HostState 'save confirmation' {[KadrHostWin]::SaveQuestion($child) -ne [IntPtr]::Zero}
    $question=[KadrHostWin]::SaveQuestion($child)
    $null=[KadrHostWin]::PostMessageW($question,0x0111,[IntPtr]2,[IntPtr]::Zero)
    Wait-HostState 'cancel close' {[KadrHostWin]::GetPropW($hwnd,'Kadr.Close') -eq [IntPtr]::Zero}
    $after=(Invoke-HostCall project_pull).snapshot
    if (!$after.modified -or (Invoke-HostCall ass_read).lines[0].text -ne 'Check cancellation'){throw 'Cancelled close lost the edits'}
    $null=Invoke-HostCall project_save_as @{path="$root\saved.ass"}
    Write-Host "Cancelled close and recovered unsaved line"
    Set-HostFlag Kadr.Close 1
    Wait-HostState 'normal close' {$editor.HasExited} 12000
    if ($editor.ExitCode -ne 0 -or [KadrHostWin]::IsWindow($child)) {throw "Bad editor exit $($editor.ExitCode)"}
    $server.StandardInput.Close()
    if (!$server.WaitForExit(3000) -or $server.ExitCode -ne 0){throw 'Bad server exit'}
    Write-Host "Normal close, editor exit $($editor.ExitCode), server exit $($server.ExitCode), shared pixels $SharedPixels"
} finally {
    foreach ($proc in @($server,$editor)) {
        if ($null -ne $proc) {
            if (!$proc.HasExited) {$proc.Kill();$proc.WaitForExit()}
            $proc.Dispose()
        }
    }
    if ($null -ne $window) { $window.Dispose() }
    if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log -Tail 10 }
    if (Test-Path -LiteralPath $root) {
        $resolved=(Resolve-Path -LiteralPath $root).Path
        $temp=(Resolve-Path -LiteralPath ([IO.Path]::GetTempPath())).Path
        if ((Split-Path -Parent $resolved) -eq $temp.TrimEnd('\') -and (Split-Path -Leaf $resolved) -match '^kadr-host-[0-9a-f]{32}$') {
            # Windows may hold an executable handle for a moment after exit.
            for ($attempt=0; $attempt -lt 12; $attempt++) {
                try {Remove-Item -LiteralPath $resolved -Recurse -Force;break}
                catch {
                    if ($attempt -ge 11) {throw}
                    Start-Sleep -Milliseconds 250
                }
            }
        }
    }
}
Write-Output 'PASS'
