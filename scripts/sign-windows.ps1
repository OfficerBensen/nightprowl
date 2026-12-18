# Signs one file with Azure Artifact Signing (formerly Trusted Signing). Tauri runs it for
# every file it signs (the app exe, the NSIS installer and uninstaller, the MSI) through the
# signCommand that scripts/setup-windows-signing.ps1 writes; it is not meant to be run by hand.
#
# signtool loads Microsoft's Artifact Signing client (the -Dlib), which signs with the
# certificate profile named in -Metadata. It signs in as the Azure app registration given by
# AZURE_TENANT_ID, AZURE_CLIENT_ID and AZURE_CLIENT_SECRET in the environment; those are never
# passed on the command line or printed.

param(
    [Parameter(Mandatory)] [string] $SignTool,
    [Parameter(Mandatory)] [string] $Dlib,
    [Parameter(Mandatory)] [string] $Metadata,
    [Parameter(Mandatory)] [string] $Path
)

$ErrorActionPreference = 'Stop'

& $SignTool sign /v /fd SHA256 /tr 'http://timestamp.acs.microsoft.com' /td SHA256 `
    /d Nightprowl /dlib $Dlib /dmdf $Metadata $Path
if ($LASTEXITCODE -ne 0) {
    Write-Error "signtool could not sign $Path (exit code $LASTEXITCODE)"
    exit $LASTEXITCODE
}
