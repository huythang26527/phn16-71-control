[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [string]$InstallDir,
    [switch]$RestorePredatorSense,
    [switch]$PurgeConfig
)

$ErrorActionPreference = 'Stop'

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    Write-Error 'Please run Uninstall.ps1 from an elevated PowerShell (or double-click Uninstall.cmd).'
    exit 1
}

. (Join-Path $PSScriptRoot 'install-paths.ps1')
$InstallDir = Get-PredatorLiteInstallDir $InstallDir
$installedExe = Join-Path $InstallDir 'predator-lite.exe'
$running = Get-Process -Name 'predator-lite' -ErrorAction SilentlyContinue | Where-Object Path -IEQ $installedExe
foreach ($proc in $running) {
    if ($PSCmdlet.ShouldProcess("predator-lite (PID $($proc.Id))", 'Stop-Process')) {
        Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 300
    }
}

$task = Get-ScheduledTask -TaskName $predatorLiteTaskName -TaskPath '\' -ErrorAction SilentlyContinue
if ($task) {
    if ($PSCmdlet.ShouldProcess($predatorLiteTaskName, 'Unregister-ScheduledTask')) {
        Unregister-ScheduledTask -TaskName $predatorLiteTaskName -TaskPath '\' -Confirm:$false
        Write-Host "Removed Scheduled Task '$predatorLiteTaskName'."
    }
}

$shortcutPath = Get-PredatorLiteShortcutPath
if ($shortcutPath -and (Test-Path -LiteralPath $shortcutPath) -and $PSCmdlet.ShouldProcess($shortcutPath, 'Remove Start Menu shortcut')) {
    Remove-Item -LiteralPath $shortcutPath -Force
    Write-Host "Removed shortcut: $shortcutPath"
}

$backupPath = Join-Path $InstallDir 'service-backup.json'
if ($RestorePredatorSense -and (Test-Path -LiteralPath $backupPath)) {
    $restoreScript = Join-Path $InstallDir 'Restore-PredatorSense.ps1'
    Assert-PredatorLiteProtectedItem $restoreScript
    if ($PSCmdlet.ShouldProcess('Acer PredatorSense', 'Restore saved service startup modes')) {
        & $restoreScript -Confirm:$false
    }
}

if (Test-Path -LiteralPath $InstallDir) {
    $ownedFiles = @('predator-lite.exe', 'autostart-task.ps1', 'Disable-PredatorSense.ps1', 'Uninstall.ps1', 'Uninstall.cmd')
    if (Test-Path -LiteralPath $backupPath) {
        Write-Warning "Saved service modes remain in $backupPath. Run Restore-PredatorSense.ps1 there to restore them."
    } else {
        $ownedFiles += 'Restore-PredatorSense.ps1', 'install-paths.ps1'
    }
    foreach ($name in $ownedFiles) {
        $file = Join-Path $InstallDir $name
        if (Test-Path -LiteralPath $file) {
            Assert-PredatorLiteProtectedItem $file
            if ($PSCmdlet.ShouldProcess($file, 'Remove installed file')) {
                Remove-Item -LiteralPath $file -Force
            }
        }
    }
    if (-not (Get-ChildItem -LiteralPath $InstallDir -Force) -and $PSCmdlet.ShouldProcess($InstallDir, 'Remove empty install directory')) {
        [IO.Directory]::Delete($InstallDir, $false)
    }
}

if ($PurgeConfig) {
    $progDataDir = Get-PredatorLiteDataDir
    $configPath = Join-Path $progDataDir 'predator-lite.ini'
    if (Test-Path -LiteralPath $configPath) {
        Assert-PredatorLitePlainItem $configPath
        if ($PSCmdlet.ShouldProcess($configPath, 'Remove saved settings')) {
            [IO.File]::Delete($configPath)
        }
    }
    if ((Test-Path -LiteralPath $progDataDir) -and -not (Get-ChildItem -LiteralPath $progDataDir -Force) -and
        $PSCmdlet.ShouldProcess($progDataDir, 'Remove empty settings directory')) {
        [IO.Directory]::Delete($progDataDir, $false)
    }
}

Write-Host 'Predator Lite uninstalled.'
