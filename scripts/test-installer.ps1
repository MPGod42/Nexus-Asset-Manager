[CmdletBinding()]
param(
    [string]$InstallerPath,
    [string]$UpgradeInstallerPath,
    [string]$TestRoot = (Join-Path $env:TEMP 'NexusAssetManager-installer-smoke'),
    [switch]$KeepArtifacts
)

$ErrorActionPreference = 'Stop'

function Assert-That([bool]$Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}

function Test-IsAdministrator {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]::new($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

if ($env:OS -ne 'Windows_NT') { throw 'The installer smoke test requires Windows.' }
if (-not (Test-IsAdministrator)) {
    throw 'Run this script from an elevated PowerShell session: the production installer is per-machine.'
}

$productName = 'Nexus Asset Manager'
$installDir = Join-Path $env:ProgramFiles $productName
$appDataDir = Join-Path $env:APPDATA 'asset-manager'
$uninstallKey = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Nexus Asset Manager'
$previewClsid = '{02756A66-38A9-4249-916A-AC9BECA3142D}'
$previewKey = "Registry::HKEY_CLASSES_ROOT\CLSID\$previewClsid\InprocServer32"

if (-not $InstallerPath) {
    $InstallerPath = Get-ChildItem (Join-Path $PSScriptRoot '..\target\release\bundle\nsis\*-setup.exe') |
        Sort-Object LastWriteTime -Descending |
        Select-Object -First 1 -ExpandProperty FullName
}
Assert-That ([bool]$InstallerPath -and (Test-Path -LiteralPath $InstallerPath -PathType Leaf)) 'Installer not found. Build it first with npm run build, or pass -InstallerPath.'
Assert-That (-not (Test-Path -LiteralPath $installDir)) "Refusing to disturb an existing install at $installDir. Use a clean Windows VM."
Assert-That (-not (Test-Path -LiteralPath $appDataDir)) "Refusing to remove existing app data at $appDataDir. Use a clean Windows VM."

$resolvedRoot = [IO.Path]::GetFullPath($TestRoot)
$tempRoot = [IO.Path]::GetFullPath($env:TEMP).TrimEnd('\') + '\'
Assert-That ($resolvedRoot.StartsWith($tempRoot, [StringComparison]::OrdinalIgnoreCase)) 'TestRoot must be under TEMP.'

if (Test-Path -LiteralPath $resolvedRoot) { Remove-Item -LiteralPath $resolvedRoot -Recurse -Force }
New-Item -ItemType Directory -Path $resolvedRoot -Force | Out-Null

try {
    Write-Host "Installing $InstallerPath silently..."
    $install = Start-Process -FilePath $InstallerPath -ArgumentList '/S', '/NS' -Wait -PassThru
    Assert-That ($install.ExitCode -eq 0) "Installer failed with exit code $($install.ExitCode)."

    $exe = Join-Path $installDir 'Nexus Asset Manager.exe'
    $uninstaller = Join-Path $installDir 'uninstall.exe'
    foreach ($path in @($exe, $uninstaller, (Join-Path $installDir 'ffmpeg\ffmpeg.exe'), (Join-Path $installDir 'Nexus3DPreviewHandler.dll'))) {
        Assert-That (Test-Path -LiteralPath $path -PathType Leaf) "Missing installed file: $path"
    }
    Assert-That (Test-Path -LiteralPath $uninstallKey) 'Uninstall registry entry was not created.'
    Assert-That (Test-Path -LiteralPath $previewKey) 'Explorer Preview Pane COM registration was not created.'

    $reinstallPath = if ($UpgradeInstallerPath) { $UpgradeInstallerPath } else { $InstallerPath }
    Assert-That (Test-Path -LiteralPath $reinstallPath -PathType Leaf) 'UpgradeInstallerPath does not point to an installer.'
    Write-Host 'Running the silent reinstall/upgrade path...'
    $reinstall = Start-Process -FilePath $reinstallPath -ArgumentList '/S', '/NS' -Wait -PassThru
    Assert-That ($reinstall.ExitCode -eq 0) "Reinstall/upgrade failed with exit code $($reinstall.ExitCode)."
    Assert-That (Test-Path -LiteralPath $exe -PathType Leaf) 'Application executable is missing after reinstall/upgrade.'
    Assert-That (Test-Path -LiteralPath $uninstallKey) 'Uninstall registry entry is missing after reinstall/upgrade.'

    Write-Host 'Exercising the installed executable, FFmpeg sidecar, scanner, and app-data initialization...'
    $env:NEXUS_APP_DATA = $appDataDir
    $smoke = Start-Process -FilePath $exe -ArgumentList '--installer-smoke-test', $resolvedRoot -Wait -PassThru -NoNewWindow
    Remove-Item Env:NEXUS_APP_DATA -ErrorAction SilentlyContinue
    Assert-That ($smoke.ExitCode -eq 0) "Installed application smoke test failed with exit code $($smoke.ExitCode)."
    Assert-That (Test-Path -LiteralPath (Join-Path $appDataDir 'library.db')) 'Installed app did not initialize its database.'

    Write-Host 'Uninstalling silently with explicit app-data cleanup...'
    $uninstall = Start-Process -FilePath $uninstaller -ArgumentList '/S', '/CLEARAPPDATA' -Wait -PassThru
    Assert-That ($uninstall.ExitCode -eq 0) "Uninstaller failed with exit code $($uninstall.ExitCode)."
    Assert-That (-not (Test-Path -LiteralPath $installDir)) 'Install directory remains after uninstall.'
    Assert-That (-not (Test-Path -LiteralPath $appDataDir)) 'App data remains after /CLEARAPPDATA uninstall.'
    Assert-That (-not (Test-Path -LiteralPath $uninstallKey)) 'Uninstall registry entry remains after uninstall.'
    Assert-That (-not (Test-Path -LiteralPath $previewKey)) 'Explorer Preview Pane COM registration remains after uninstall.'

    Write-Host 'Installer smoke test passed.'
}
finally {
    Remove-Item Env:NEXUS_APP_DATA -ErrorAction SilentlyContinue
    if (-not $KeepArtifacts -and (Test-Path -LiteralPath $resolvedRoot)) {
        Remove-Item -LiteralPath $resolvedRoot -Recurse -Force
    }
}
