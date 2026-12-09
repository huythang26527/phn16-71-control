[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [switch]$IncludeAssistants
)

$ErrorActionPreference = 'Stop'

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    throw 'Run this script from an elevated PowerShell.'
}

. (Join-Path $PSScriptRoot 'install-paths.ps1')
$installDir = Get-PredatorLiteInstallDir
Assert-PredatorLiteProtectedItem (Join-Path $installDir 'predator-lite.exe')
$backupPath = Join-Path $installDir 'service-backup.json'
$targets = $predatorLiteCoreServices
if ($IncludeAssistants) {
    $targets += $predatorLiteAssistantServices
}

$serviceLock = $null
if (-not $WhatIfPreference) {
    $serviceLock = Lock-PredatorLiteServiceBackup
}
try {
    $backup = Read-PredatorLiteServiceBackup $backupPath
    $services = Get-CimInstance Win32_Service | Where-Object Name -In $targets
    if (-not $services) {
        Write-Host 'No PredatorSense/Acer services to disable.'
        return
    }

    $servicesWithoutBackup = $services | Where-Object { -not $backup.Contains($_.Name) }
    if ($servicesWithoutBackup) {
        if (-not $PSCmdlet.ShouldProcess($backupPath, 'Save original Acer service startup modes')) {
            return
        }
        foreach ($service in $servicesWithoutBackup) {
            if ($service.StartMode -cnotin @('Auto', 'Manual', 'Disabled')) {
                throw "Unexpected startup mode on Acer service $($service.Name)."
            }
            $backup[$service.Name] = $service.StartMode
        }

        $tempBackup = Join-Path $installDir ([IO.Path]::GetRandomFileName())
        try {
            $backup | ConvertTo-Json | Set-Content -LiteralPath $tempBackup -Encoding UTF8
            Set-PredatorLiteOwnerForNewItem $tempBackup
            if (Test-Path -LiteralPath $backupPath) {
                [IO.File]::Replace($tempBackup, $backupPath, [NullString]::Value)
            } else {
                [IO.File]::Move($tempBackup, $backupPath)
            }
            Write-Host "Saved original Acer service startup modes: $backupPath"
        } finally {
            if (Test-Path -LiteralPath $tempBackup) {
                Remove-Item -LiteralPath $tempBackup -Force
            }
        }
    }

    foreach ($service in $services) {
        if ($PSCmdlet.ShouldProcess($service.Name, 'Stop service and disable startup')) {
            if ((Get-Service -Name $service.Name).Status -ne 'Stopped') {
                Stop-Service -Name $service.Name
            }
            Set-Service -Name $service.Name -StartupType Disabled
        }
    }

    $processNames = @('PredatorSense', 'AcerAgentService', 'AcerHardwareService', 'AcerSysMonitorService',
        'AcerSysHardwareService', 'AcerService', 'AcerLightingService')
    if ($IncludeAssistants) {
        $processNames += 'AcerQAAgent', 'AQAUserPS', 'AcerCCAgent', 'ACCUserPS'
    }
    $processes = Get-Process -Name $processNames -ErrorAction SilentlyContinue
    foreach ($process in $processes) {
        if ($PSCmdlet.ShouldProcess("$($process.ProcessName) (PID $($process.Id))", 'Stop Acer process')) {
            Stop-Process -InputObject $process -Force -ErrorAction SilentlyContinue
        }
    }
} finally {
    if ($serviceLock) {
        $serviceLock.ReleaseMutex()
        $serviceLock.Dispose()
    }
}
