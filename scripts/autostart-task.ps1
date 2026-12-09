[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [switch]$Install,
    [switch]$Uninstall
)

$ErrorActionPreference = 'Stop'

. (Join-Path $PSScriptRoot 'install-paths.ps1')

if ($Install -and $Uninstall) {
    Write-Error 'Use only one of -Install or -Uninstall.'
    exit 1
}

if ($Install) {
    $isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    if (-not $isAdmin) {
        Write-Error 'Run PowerShell as Administrator to register the Highest-level Scheduled Task.'
        exit 1
    }
    $installDir = Get-PredatorLiteInstallDir
    $exePath = Join-Path $installDir 'predator-lite.exe'
    if (-not (Test-Path -LiteralPath $exePath)) {
        Write-Error 'Run Install.ps1 before enabling autostart.'
        exit 1
    }
    Assert-PredatorLiteProtectedItem $exePath
    $userId = [Security.Principal.WindowsIdentity]::GetCurrent().Name
    $action = New-ScheduledTaskAction -Execute $exePath -Argument '--tray' -WorkingDirectory $installDir
    $trigger = New-ScheduledTaskTrigger -AtLogOn -User $userId
    $principal = New-ScheduledTaskPrincipal -UserId $userId -LogonType Interactive -RunLevel Highest
    $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit (New-TimeSpan -Seconds 0) -MultipleInstances IgnoreNew

    if ($PSCmdlet.ShouldProcess($predatorLiteTaskName, "Register-ScheduledTask ($exePath --tray)")) {
        Register-ScheduledTask -TaskName $predatorLiteTaskName -TaskPath '\' -Description $predatorLiteTaskDescription `
            -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
        Write-Host "Registered autostart '$predatorLiteTaskName' ($exePath --tray)."
    }
    return
}

if ($Uninstall) {
    $isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    if (-not $isAdmin) {
        Write-Error 'Run PowerShell as Administrator to remove the Scheduled Task.'
        exit 1
    }
    $existing = Get-ScheduledTask -TaskName $predatorLiteTaskName -TaskPath '\' -ErrorAction SilentlyContinue
    if (-not $existing) {
        Write-Host "Scheduled Task '$predatorLiteTaskName' does not exist."
        return
    }
    if ($PSCmdlet.ShouldProcess($predatorLiteTaskName, 'Unregister-ScheduledTask')) {
        Unregister-ScheduledTask -TaskName $predatorLiteTaskName -TaskPath '\' -Confirm:$false
        Write-Host "Removed Scheduled Task '$predatorLiteTaskName'."
    }
    return
}

$task = Get-ScheduledTask -TaskName $predatorLiteTaskName -TaskPath '\' -ErrorAction SilentlyContinue
if ($task) {
    Write-Host "Scheduled Task '$predatorLiteTaskName': State=$($task.State), RunLevel=$($task.Principal.RunLevel)"
    $task.Actions | ForEach-Object { Write-Host "  Action: $($_.Execute) $($_.Arguments)" }
} else {
    Write-Host "Scheduled Task '$predatorLiteTaskName' is not installed. Use -Install to enable autostart."
}
