# Sets up Authenticode signing for a Windows release build and writes a Tauri config file to
# merge into it:
#   $config = .\scripts\setup-windows-signing.ps1
#   npm run tauri build -- --config $config
# The Release workflow runs it; you can also run it before a local build. It reads the
# environment and picks one way to sign:
#
#   Azure Artifact Signing (formerly Trusted Signing):
#     AZURE_TENANT_ID, AZURE_CLIENT_ID, AZURE_CLIENT_SECRET   an app registration allowed to
#                                                            sign with the profile below
#     ARTIFACT_SIGNING_ENDPOINT   e.g. https://eus.codesigning.azure.net
#     ARTIFACT_SIGNING_ACCOUNT    the Artifact Signing account name
#     ARTIFACT_SIGNING_PROFILE    the certificate profile name
#   A code-signing certificate:
#     WINDOWS_CERTIFICATE + WINDOWS_CERTIFICATE_PASSWORD   a base64 .pfx, imported into the
#                                                         current user's certificate store
#     or WINDOWS_CERTIFICATE_THUMBPRINT   a certificate already in that store (for example
#                                         one on a USB token)
#     WINDOWS_TIMESTAMP_URL   optional RFC 3161 timestamp server (default: DigiCert's)
#
# With none of these set, it writes nothing and the build is unsigned. A partial set is an
# error, so a missing secret never silently ships an unsigned release.
# It returns the config file's path (nothing when unsigned), and writes it to GITHUB_OUTPUT as
# "config" when that is set (empty when unsigned). Secrets are never written to the config file or printed.

param(
    # Where to put the config file and the Artifact Signing client.
    [string] $OutDir = [System.IO.Path]::GetTempPath()
)

$ErrorActionPreference = 'Stop'

# Microsoft's Artifact Signing client for signtool, pinned. The hash is NuGet's packageHash
# (SHA-512, base64) from https://api.nuget.org/v3/catalog0/data/2026.11.03.23.59.51/microsoft.artifactsigning.client.1.0.151.json
$ClientVersion = '1.0.151'
$ClientSha512  = 'BvPApD/Bxbzj2uf8qBYJ0wPoZYvAySHfrsIMZ2JkMQXy7NdTbQ81Gs71A0n/tOYOIWk3xpKY3YVZ1VtH0jcZhQ=='
$ClientUrl     = "https://api.nuget.org/v3-flatcontainer/microsoft.artifactsigning.client/$ClientVersion/microsoft.artifactsigning.client.$ClientVersion.nupkg"
$DefaultTimestampUrl = 'http://timestamp.digicert.com'
$CodeSigningEku = '1.3.6.1.5.5.7.3.3'

function Test-Set([string] $Name) { -not [string]::IsNullOrEmpty([Environment]::GetEnvironmentVariable($Name)) }

function Write-Output-Config([string] $Path) {
    if ($env:GITHUB_OUTPUT) { Add-Content -Path $env:GITHUB_OUTPUT -Value "config=$Path" -Encoding utf8 }
}

function Assert-AllSet([string] $What, [string[]] $Names) {
    $missing = @($Names | Where-Object { -not (Test-Set $_) })
    if ($missing.Count -gt 0) { throw "$What signing is partly set up; missing: $($missing -join ', ')" }
}

function Find-SignTool {
    # The Artifact Signing client needs signtool from Windows SDK 10.0.22621 or later.
    $kits = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    $found = Get-ChildItem -Path $kits -Directory -Filter '10.*' -ErrorAction SilentlyContinue |
        Where-Object { Test-Path (Join-Path $_.FullName 'x64\signtool.exe') } |
        Sort-Object { [version] $_.Name } -Descending |
        Select-Object -First 1
    if (-not $found -or [version] $found.Name -lt [version] '10.0.22621.0') {
        throw "signtool from Windows SDK 10.0.22621 or later is needed (looked in $kits)"
    }
    Join-Path $found.FullName 'x64\signtool.exe'
}

function Get-ArtifactSigningClient([string] $Dir) {
    $dlib = Join-Path $Dir "lib\bin\x64\Azure.CodeSigning.Dlib.dll"
    if (Test-Path $dlib) { return $dlib }

    New-Item -ItemType Directory -Force -Path $Dir | Out-Null
    $package = Join-Path $Dir "client-$ClientVersion.zip"
    Write-Host "Downloading the Artifact Signing client $ClientVersion"
    $ProgressPreference = 'SilentlyContinue'
    Invoke-WebRequest -Uri $ClientUrl -OutFile $package -UseBasicParsing

    $sha = [System.Security.Cryptography.SHA512]::Create()
    try {
        $stream = [System.IO.File]::OpenRead($package)
        try { $actual = [Convert]::ToBase64String($sha.ComputeHash($stream)) } finally { $stream.Dispose() }
    } finally { $sha.Dispose() }
    if ($actual -ne $ClientSha512) {
        Remove-Item $package
        throw "SHA-512 mismatch for the Artifact Signing client: got $actual, expected $ClientSha512"
    }

    Expand-Archive -Path $package -DestinationPath (Join-Path $Dir 'lib') -Force
    Remove-Item $package
    if (-not (Test-Path $dlib)) { throw 'Azure.CodeSigning.Dlib.dll not found in the Artifact Signing client' }
    $dlib
}

function Write-Config([string] $Path, [hashtable] $Windows) {
    $config = @{ bundle = @{ windows = $Windows } }
    # No BOM: Tauri reads it as plain JSON.
    [System.IO.File]::WriteAllText($Path, ($config | ConvertTo-Json -Depth 6), (New-Object System.Text.UTF8Encoding $false))
    Write-Host "Signing config: $Path"
    Write-Output-Config $Path
    $Path
}

$OutDir = [System.IO.Path]::GetFullPath($OutDir)
$ConfigPath = Join-Path $OutDir 'nightprowl-signing.conf.json'

$artifact = @('AZURE_TENANT_ID', 'AZURE_CLIENT_ID', 'AZURE_CLIENT_SECRET',
              'ARTIFACT_SIGNING_ENDPOINT', 'ARTIFACT_SIGNING_ACCOUNT', 'ARTIFACT_SIGNING_PROFILE')
$pfx = @('WINDOWS_CERTIFICATE', 'WINDOWS_CERTIFICATE_PASSWORD')

$useArtifact = @($artifact | Where-Object { Test-Set $_ }).Count -gt 0
$usePfx = @($pfx | Where-Object { Test-Set $_ }).Count -gt 0
$useThumbprint = Test-Set 'WINDOWS_CERTIFICATE_THUMBPRINT'

if (@($useArtifact, $usePfx, $useThumbprint | Where-Object { $_ }).Count -gt 1) {
    throw 'Set up only one way to sign: Artifact Signing, WINDOWS_CERTIFICATE or WINDOWS_CERTIFICATE_THUMBPRINT'
}

if ($useArtifact) {
    Assert-AllSet 'Artifact Signing' $artifact
    $signTool = Find-SignTool
    $dir = Join-Path $OutDir 'nightprowl-artifact-signing'
    $dlib = Get-ArtifactSigningClient $dir
    $metadata = Join-Path $dir 'metadata.json'
    $meta = @{
        Endpoint               = $env:ARTIFACT_SIGNING_ENDPOINT
        CodeSigningAccountName = $env:ARTIFACT_SIGNING_ACCOUNT
        CertificateProfileName = $env:ARTIFACT_SIGNING_PROFILE
    }
    [System.IO.File]::WriteAllText($metadata, ($meta | ConvertTo-Json), (New-Object System.Text.UTF8Encoding $false))

    $script = Join-Path $PSScriptRoot 'sign-windows.ps1'
    Write-Host "Signing with Artifact Signing (account $env:ARTIFACT_SIGNING_ACCOUNT, profile $env:ARTIFACT_SIGNING_PROFILE) using $signTool"
    Write-Config $ConfigPath @{
        signCommand = @{
            cmd  = 'powershell'
            args = @('-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', $script,
                     '-SignTool', $signTool, '-Dlib', $dlib, '-Metadata', $metadata, '-Path', '%1')
        }
    }
    exit 0
}

if ($usePfx -or $useThumbprint) {
    if ($usePfx) {
        Assert-AllSet 'Certificate' $pfx
        $file = Join-Path $OutDir "nightprowl-signing-$([guid]::NewGuid()).pfx"
        try {
            [System.IO.File]::WriteAllBytes($file, [Convert]::FromBase64String($env:WINDOWS_CERTIFICATE))
            $password = ConvertTo-SecureString $env:WINDOWS_CERTIFICATE_PASSWORD -AsPlainText -Force
            $imported = Import-PfxCertificate -FilePath $file -CertStoreLocation Cert:\CurrentUser\My -Password $password
        } finally {
            Remove-Item $file -ErrorAction SilentlyContinue
        }
        $cert = @($imported | Where-Object { $_.HasPrivateKey }) | Select-Object -First 1
        if (-not $cert) { throw 'WINDOWS_CERTIFICATE has no certificate with a private key' }
    } else {
        $thumbprint = ($env:WINDOWS_CERTIFICATE_THUMBPRINT -replace '\s', '').ToUpperInvariant()
        $cert = Get-Item -Path "Cert:\CurrentUser\My\$thumbprint" -ErrorAction SilentlyContinue
        if (-not $cert) { throw "No certificate $thumbprint in the current user's personal store" }
        if (-not $cert.HasPrivateKey) { throw "Certificate $thumbprint has no private key here" }
    }

    if (-not ($cert.EnhancedKeyUsageList | Where-Object { $_.ObjectId -eq $CodeSigningEku })) {
        throw "Certificate $($cert.Thumbprint) ($($cert.Subject)) is not for code signing"
    }
    if ($cert.NotAfter -lt (Get-Date)) { throw "Certificate $($cert.Thumbprint) expired on $($cert.NotAfter)" }

    $timestamp = if (Test-Set 'WINDOWS_TIMESTAMP_URL') { $env:WINDOWS_TIMESTAMP_URL } else { $DefaultTimestampUrl }
    Write-Host "Signing with certificate $($cert.Thumbprint): $($cert.Subject), valid until $($cert.NotAfter); timestamps from $timestamp"
    Write-Config $ConfigPath @{
        certificateThumbprint = $cert.Thumbprint
        digestAlgorithm       = 'sha256'
        timestampUrl          = $timestamp
        tsp                   = $true
    }
    exit 0
}

Write-Host 'No Windows signing secrets are set: the build is unsigned.'
Write-Output-Config ''
