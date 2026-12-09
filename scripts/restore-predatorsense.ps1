[CmdletBinding(SupportsShouldProcess = $true)]
param()

$ErrorActionPreference = 'Stop'

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    throw 'Run this script from an elevated PowerShell.'
}

. (Join-Path $PSScriptRoot 'install-paths.ps1')
$installDir = Get-PredatorLiteInstallDir
$backupPath = Join-Path $installDir 'service-backup.json'

$serviceLock = $null
if (-not $WhatIfPreference) {
    $serviceLock = Lock-PredatorLiteServiceBackup
}
try {
    $backup = Read-PredatorLiteServiceBackup $backupPath
    if (-not $backup.Count) {
        Write-Warning 'No saved Acer service startup modes were found in the protected installation directory.'
        return
    }

    $restoredAll = $true
    foreach ($entry in $backup.GetEnumerator()) {
        $service = Get-Service -Name $entry.Key -ErrorAction SilentlyContinue
        if (-not $service) {
            Write-Host "Skipped service that is no longer installed: $($entry.Key)"
            continue
        }

        $startup = switch ($entry.Value) {
            'Auto'     { 'Automatic' }
            'Manual'   { 'Manual' }
            'Disabled' { 'Disabled' }
        }
        if ($PSCmdlet.ShouldProcess($service.Name, "Restore startup mode to $startup")) {
            Set-Service -Name $service.Name -StartupType $startup
            if ($startup -eq 'Automatic' -and $service.Status -ne 'Running') {
                Start-Service -Name $service.Name
            }
        } else {
            $restoredAll = $false
        }
    }

    if ($restoredAll -and $PSCmdlet.ShouldProcess($backupPath, 'Remove restored service backup')) {
        Remove-Item -LiteralPath $backupPath -Force
    }
} finally {
    if ($serviceLock) {
        $serviceLock.ReleaseMutex()
        $serviceLock.Dispose()
    }
}
