# Fetches VcXsrv (the X server bundled with the Windows build for SSH X11 forwarding)
# into src-tauri/vendor/vcxsrv, which tauri.windows.conf.json bundles as resources/vcxsrv.
#
# Downloads the pinned release from the official repository, checks its SHA-256, and
# unpacks the installer with 7-Zip without running it. Needs 7-Zip (winget install 7zip.7zip).
# Run from anywhere:  powershell -ExecutionPolicy Bypass -File scripts/fetch-vcxsrv.ps1
#
# VcXsrv is GPL-3.0; it runs as a separate program. Its license is copied next to it, and
# its source is at https://github.com/marchaesen/vcxsrv/tree/<version>.

$ErrorActionPreference = 'Stop'

$Version = '21.1.16.1'
$Asset   = "vcxsrv-64.$Version.installer.exe"
$Sha256  = 'df7fed8f49665d0592528ab6be9d07111ea73c6848283d128b77690e05b8f90b'
$Url     = "https://github.com/marchaesen/vcxsrv/releases/download/$Version/$Asset"
$License = "https://raw.githubusercontent.com/marchaesen/vcxsrv/$Version/COPYING"

$Dest = Join-Path $PSScriptRoot '..\src-tauri\vendor\vcxsrv'
$Dest = [System.IO.Path]::GetFullPath($Dest)
$Stamp = Join-Path $Dest '.version'

if ((Test-Path $Stamp) -and ((Get-Content $Stamp -Raw).Trim() -eq $Version)) {
    Write-Host "VcXsrv $Version is already in $Dest"
    exit 0
}

$SevenZip = @(
    (Get-Command 7z -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source),
    "$env:ProgramFiles\7-Zip\7z.exe",
    "${env:ProgramFiles(x86)}\7-Zip\7z.exe"
) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
if (-not $SevenZip) { throw '7-Zip is required: winget install 7zip.7zip' }

$Work = Join-Path ([System.IO.Path]::GetTempPath()) "nightprowl-vcxsrv-$([guid]::NewGuid())"
New-Item -ItemType Directory -Path $Work | Out-Null
try {
    $Installer = Join-Path $Work $Asset
    Write-Host "Downloading $Url"
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest -Uri $Url -OutFile $Installer -UseBasicParsing

    $Actual = (Get-FileHash -Algorithm SHA256 $Installer).Hash.ToLowerInvariant()
    if ($Actual -ne $Sha256) { throw "SHA-256 mismatch for ${Asset}: got $Actual, expected $Sha256" }

    $Unpacked = Join-Path $Work 'x'
    & $SevenZip x -y "-o$Unpacked" $Installer | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "7-Zip failed ($LASTEXITCODE)" }
    if (-not (Test-Path (Join-Path $Unpacked 'vcxsrv.exe'))) { throw 'vcxsrv.exe not found in the installer' }

    # Not needed to run the server: installer files, the launcher wizard, PuTTY's plink
    # and the demo clients.
    foreach ($n in '$PLUGINSDIR', 'uninstall.exe', 'xlaunch.exe', 'plink.exe',
                   'xcalc.exe', 'XCalc', 'XCalc-color', 'xclock.exe', 'XClock', 'XClock-color') {
        $p = Join-Path $Unpacked $n
        if (Test-Path -LiteralPath $p) { Remove-Item -LiteralPath $p -Recurse -Force }
    }

    Invoke-WebRequest -Uri $License -OutFile (Join-Path $Unpacked 'COPYING') -UseBasicParsing
    Set-Content -Path (Join-Path $Unpacked 'SOURCE.txt') -Encoding ascii -Value @(
        "VcXsrv $Version, GPL-3.0 (see COPYING).",
        "Source: https://github.com/marchaesen/vcxsrv/tree/$Version",
        "Unmodified binaries from $Url"
    )
    Set-Content -Path (Join-Path $Unpacked '.version') -Encoding ascii -Value $Version

    if (Test-Path $Dest) { Remove-Item -LiteralPath $Dest -Recurse -Force }
    New-Item -ItemType Directory -Path (Split-Path $Dest) -Force | Out-Null
    Move-Item -LiteralPath $Unpacked -Destination $Dest
    Write-Host "VcXsrv $Version is in $Dest"
}
finally {
    Remove-Item -LiteralPath $Work -Recurse -Force -ErrorAction SilentlyContinue
}
