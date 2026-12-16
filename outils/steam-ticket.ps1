<#
.SYNOPSIS
  Makes steam-ticket.bin, the proof of purchase the Stella of The End engine
  asks for, on the Windows PC where you installed the game with Steam.

.DESCRIPTION
  With the Steam client open and signed in to the account that owns the game,
  this script loads the steam_api64.dll of YOUR copy of the game and asks
  Steam for an authentication ticket. Steam answers with an ownership ticket
  that it signs: it names the game (AppID 2510770) and your licence, and it
  can be used for a first start for 21 days. The engine checks Steam's
  signature; once it has accepted the ticket, it keeps a copy and does not
  ask again.

  The ticket also contains your Steam account ID and your IP address. It is
  personal: do not share it, do not post it.

  Nothing in the game folder is changed, and nothing is sent anywhere but to
  your own Steam client. The script compiles a small helper with the C#
  compiler that comes with Windows (.NET Framework 4), runs it as a 64-bit
  x64 program (also under the x64 emulation of Windows on ARM), then deletes
  it.

.PARAMETER GameFolder
  The installed game folder. By default it is found through Steam.

.PARAMETER OutFile
  Where to write the ticket. By default: steam-ticket.bin on your desktop.

.EXAMPLE
  powershell -ExecutionPolicy Bypass -File steam-ticket.ps1
.EXAMPLE
  powershell -ExecutionPolicy Bypass -File steam-ticket.ps1 -GameFolder "D:\SteamLibrary\steamapps\common\Stella of The End"
#>
param(
    [string]$GameFolder,
    [string]$OutFile
)

$ErrorActionPreference = 'Stop'
$AppId = 2510770

function Stop-WithMessage([string]$Text) {
    Write-Host ''
    Write-Host $Text -ForegroundColor Yellow
    exit 1
}

# --- The game folder ----------------------------------------------------------
function Find-GameFolder {
    $steam = $null
    foreach ($key in 'HKCU:\Software\Valve\Steam', 'HKLM:\SOFTWARE\WOW6432Node\Valve\Steam', 'HKLM:\SOFTWARE\Valve\Steam') {
        $p = Get-ItemProperty -Path $key -ErrorAction SilentlyContinue
        if ($p -and $p.SteamPath) { $steam = $p.SteamPath; break }
        if ($p -and $p.InstallPath) { $steam = $p.InstallPath; break }
    }
    if (-not $steam) { return $null }
    $libraries = @($steam)
    $vdf = Join-Path $steam 'steamapps\libraryfolders.vdf'
    if (Test-Path -LiteralPath $vdf) {
        foreach ($m in [regex]::Matches((Get-Content -LiteralPath $vdf -Raw), '"path"\s+"([^"]+)"')) {
            $libraries += $m.Groups[1].Value -replace '\\\\', '\'
        }
    }
    foreach ($lib in $libraries) {
        $acf = Join-Path $lib "steamapps\appmanifest_$AppId.acf"
        if (Test-Path -LiteralPath $acf) {
            $m = [regex]::Match((Get-Content -LiteralPath $acf -Raw), '"installdir"\s+"([^"]+)"')
            if ($m.Success) {
                $dir = Join-Path $lib ("steamapps\common\" + $m.Groups[1].Value)
                if (Test-Path -LiteralPath $dir) { return $dir }
            }
        }
    }
    return $null
}

if (-not $GameFolder) { $GameFolder = Find-GameFolder }
if (-not $GameFolder) {
    Stop-WithMessage ("The game folder was not found through Steam. Run the script again with " +
        "-GameFolder ""<the folder that holds Stella_of_The_End.exe>"".")
}
$dll = Join-Path $GameFolder 'steam_api64.dll'
if (-not (Test-Path -LiteralPath $dll)) {
    Stop-WithMessage "steam_api64.dll was not found in $GameFolder. Give the folder of the installed game with -GameFolder."
}
if (-not $OutFile) { $OutFile = Join-Path ([Environment]::GetFolderPath('Desktop')) 'steam-ticket.bin' }
$OutFile = [IO.Path]::GetFullPath($OutFile)

# --- Steam must be open --------------------------------------------------------
if (-not (Get-Process -Name 'steam' -ErrorAction SilentlyContinue)) {
    Stop-WithMessage "Steam is not running. Open Steam, sign in to the account that owns Stella of The End, then run this script again."
}

# --- The C# compiler of Windows -------------------------------------------------
$csc = @(
    "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe",
    "$env:WINDIR\Microsoft.NET\Framework\v4.0.30319\csc.exe"
) | Where-Object { Test-Path -LiteralPath $_ } | Select-Object -First 1
if (-not $csc) {
    Stop-WithMessage "The C# compiler of .NET Framework 4 (csc.exe) was not found in $env:WINDIR\Microsoft.NET."
}

# The helper: loads the given steam_api64.dll, starts the Steam API for the game,
# checks that the account owns it, asks for a ticket and writes its bytes.
# Exit codes: 0 written, 2 DLL not loaded, 3 Steam API refused, 4 no ticket,
# 5 game not owned. It prints nothing.
$source = @'
using System;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
static class Ticket {
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr LoadLibraryW(string p);
    [DllImport("steam_api64")] [return: MarshalAs(UnmanagedType.I1)] static extern bool SteamAPI_Init();
    [DllImport("steam_api64")] static extern void SteamAPI_Shutdown();
    [DllImport("steam_api64")] static extern void SteamAPI_RunCallbacks();
    [DllImport("steam_api64")] static extern IntPtr SteamAPI_SteamUser_v021();
    [DllImport("steam_api64")] static extern IntPtr SteamAPI_SteamApps_v008();
    [DllImport("steam_api64")] [return: MarshalAs(UnmanagedType.I1)] static extern bool SteamAPI_ISteamApps_BIsSubscribed(IntPtr a);
    [DllImport("steam_api64")] static extern uint SteamAPI_ISteamUser_GetAuthSessionTicket(IntPtr u, byte[] b, int n, out uint l, IntPtr identity);
    [DllImport("steam_api64")] static extern void SteamAPI_ISteamUser_CancelAuthTicket(IntPtr u, uint h);
    static int Main(string[] a) {
        Environment.SetEnvironmentVariable("SteamAppId", a[2]);
        Environment.SetEnvironmentVariable("SteamGameId", a[2]);
        if (LoadLibraryW(a[0]) == IntPtr.Zero) return 2;
        if (!SteamAPI_Init()) return 3;
        try {
            if (!SteamAPI_ISteamApps_BIsSubscribed(SteamAPI_SteamApps_v008())) return 5;
            IntPtr u = SteamAPI_SteamUser_v021();
            byte[] b = new byte[4096];
            uint l;
            uint h = SteamAPI_ISteamUser_GetAuthSessionTicket(u, b, b.Length, out l, IntPtr.Zero);
            for (int i = 0; i < 30; i++) { SteamAPI_RunCallbacks(); Thread.Sleep(100); }
            if (h == 0 || l == 0) return 4;
            byte[] t = new byte[l];
            Array.Copy(b, t, (int)l);
            File.WriteAllBytes(a[1], t);
            SteamAPI_ISteamUser_CancelAuthTicket(u, h);
            return 0;
        } finally {
            SteamAPI_Shutdown();
        }
    }
}
'@

$work = Join-Path ([IO.Path]::GetTempPath()) ("stella-ticket-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work | Out-Null
try {
    $cs = Join-Path $work 'Ticket.cs'
    $exe = Join-Path $work 'Ticket.exe'
    $tmpTicket = Join-Path $work 'steam-ticket.bin'
    Set-Content -LiteralPath $cs -Value $source -Encoding UTF8
    & $csc /nologo /platform:x64 /target:exe "/out:$exe" $cs | Out-Null
    if ($LASTEXITCODE -ne 0 -or -not (Test-Path -LiteralPath $exe)) { Stop-WithMessage "The helper could not be compiled." }

    Write-Host "Asking Steam for a proof of purchase (a few seconds)..."
    # The Steam API writes details of the account on the helper's output: they are
    # thrown away, never shown.
    $p = Start-Process -FilePath $exe -ArgumentList @("""$dll""", """$tmpTicket""", "$AppId") -WorkingDirectory $work `
        -NoNewWindow -Wait -PassThru -RedirectStandardOutput (Join-Path $work 'out.txt') -RedirectStandardError (Join-Path $work 'err.txt')
    switch ($p.ExitCode) {
        0 { }
        2 { Stop-WithMessage "steam_api64.dll could not be loaded. It must be the 64-bit DLL of the installed game." }
        3 { Stop-WithMessage "Steam did not answer. Make sure Steam is open and signed in to the account that owns Stella of The End (not in offline mode), then try again." }
        5 { Stop-WithMessage "The Steam account that is signed in does not own Stella of The End." }
        default { Stop-WithMessage "Steam gave no ticket (code $($p.ExitCode)). Try again in a moment." }
    }
    $bytes = [IO.File]::ReadAllBytes($tmpTicket)

    # Date until which the ticket can be used for a first start (field of the ownership ticket).
    $o = if ([BitConverter]::ToUInt32($bytes, 0) -eq 20) { 56 } else { 0 }
    $until = [DateTimeOffset]::FromUnixTimeSeconds([BitConverter]::ToUInt32($bytes, $o + 36)).LocalDateTime

    New-Item -ItemType Directory -Path (Split-Path -Parent $OutFile) -Force | Out-Null
    [IO.File]::WriteAllBytes($OutFile, $bytes)
    Write-Host ''
    Write-Host "Written: $OutFile" -ForegroundColor Green
    Write-Host ("Copy it into the game folder of your phone (/sdcard/StellaOfTheEnd/) or of your Mac, " +
        "and start the game before " + $until.ToString('d MMMM yyyy') + ". The engine then keeps its own copy.")
    Write-Host "This file is personal (it holds your Steam account ID and IP address): do not share it or post it."
}
finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
}
