[CmdletBinding(SupportsShouldProcess = $true)]
param(
    [string]$InstallDir,
    [switch]$DisablePredatorSense,
    [switch]$EnableAutostart,
    [switch]$NoLaunch
)

$ErrorActionPreference = 'Stop'

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    Write-Error 'Please run Install.ps1 from an elevated PowerShell (or double-click Install.cmd).'
    exit 1
}

. (Join-Path $PSScriptRoot 'install-paths.ps1')
$InstallDir = Get-PredatorLiteInstallDir $InstallDir
$exeSource = Join-Path $PSScriptRoot 'predator-lite.exe'
if (-not (Test-Path -LiteralPath $exeSource)) {
    $repoRoot = Split-Path -Path $PSScriptRoot -Parent
    $exeFallback = Join-Path $repoRoot 'target\release\predator-lite.exe'
    if (Test-Path -LiteralPath $exeFallback) {
        $exeSource = $exeFallback
    } else {
        Write-Error "predator-lite.exe not found next to Install.ps1 or at $exeFallback"
        exit 1
    }
}
Assert-PredatorLitePlainItem $exeSource

$installedExe = Join-Path $InstallDir 'predator-lite.exe'
$helpers = @('install-paths.ps1', 'autostart-task.ps1', 'Disable-PredatorSense.ps1', 'Restore-PredatorSense.ps1', 'Uninstall.ps1', 'Uninstall.cmd')
foreach ($helper in $helpers) {
    Assert-PredatorLitePlainItem (Join-Path $PSScriptRoot $helper)
}
foreach ($name in @('predator-lite.exe') + $helpers) {
    $destination = Join-Path $InstallDir $name
    if (Test-Path -LiteralPath $destination) {
        Assert-PredatorLiteProtectedItem $destination
    }
}

$running = Get-Process -Name 'predator-lite' -ErrorAction SilentlyContinue | Where-Object Path -IEQ $installedExe
foreach ($proc in $running) {
    if ($PSCmdlet.ShouldProcess("predator-lite (PID $($proc.Id))", 'Stop-Process')) {
        Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
    }
}

if (-not (Test-Path -LiteralPath $InstallDir)) {
    if ($PSCmdlet.ShouldProcess($InstallDir, 'New-Item Directory')) {
        New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
        Set-PredatorLiteOwnerForNewItem $InstallDir -Directory
    }
}

if ($PSCmdlet.ShouldProcess($installedExe, "Copy from $exeSource")) {
    Copy-Item -LiteralPath $exeSource -Destination $installedExe -Force
    Set-PredatorLiteOwnerForNewItem $installedExe
}

foreach ($helper in $helpers) {
    $srcHelper = Join-Path $PSScriptRoot $helper
    $dstHelper = Join-Path $InstallDir $helper
    if ($PSCmdlet.ShouldProcess($dstHelper, "Copy helper $helper")) {
        Copy-Item -LiteralPath $srcHelper -Destination $dstHelper -Force
        Set-PredatorLiteOwnerForNewItem $dstHelper
    }
}

$portableIni = Join-Path $PSScriptRoot 'predator-lite.ini'
if (Test-Path -LiteralPath $portableIni) {
    Assert-PredatorLitePlainItem $portableIni
    $progDataDir = Get-PredatorLiteDataDir
    $progDataIni = Join-Path $progDataDir 'predator-lite.ini'
    if (-not (Test-Path -LiteralPath $progDataIni) -and $PSCmdlet.ShouldProcess($progDataIni, 'Migrate portable settings')) {
        [IO.Directory]::CreateDirectory($progDataDir) | Out-Null
        Set-PredatorLiteOwnerForNewItem $progDataDir -Directory -AllowChildCreation
        [IO.File]::Copy($portableIni, $progDataIni, $false)
    }
}

$autostartScript = Join-Path $InstallDir 'autostart-task.ps1'
if ($EnableAutostart) {
    if ($PSCmdlet.ShouldProcess($predatorLiteTaskName, 'Enable autostart')) {
        Assert-PredatorLiteProtectedItem $autostartScript
        & $autostartScript -Install -Confirm:$false
    }
} else {
    $task = Get-ScheduledTask -TaskName $predatorLiteTaskName -TaskPath '\' -ErrorAction SilentlyContinue
    if ($task -and ($task.Description -ne $predatorLiteTaskDescription -or
            @($task.Actions).Count -ne 1 -or $task.Actions.Execute -ine $installedExe -or
            $task.Actions.Arguments -ne '--tray' -or $task.Actions.WorkingDirectory -ine $InstallDir) -and
        $PSCmdlet.ShouldProcess($predatorLiteTaskName, 'Remove legacy or invalid autostart')) {
        Unregister-ScheduledTask -TaskName $predatorLiteTaskName -TaskPath '\' -Confirm:$false
        Write-Host 'Removed the old autostart task. Use -EnableAutostart to enable it again.'
    }
}

$shortcutPath = Get-PredatorLiteShortcutPath
if ($shortcutPath -and $PSCmdlet.ShouldProcess($shortcutPath, 'Create Start Menu shortcut')) {
    $wsh = New-Object -ComObject WScript.Shell
    $sc = $wsh.CreateShortcut($shortcutPath)
    $sc.TargetPath = $installedExe
    $sc.WorkingDirectory = $InstallDir
    $sc.Description = 'Predator Lite - Acer PHN16-71 Control'
    $sc.IconLocation = "$installedExe,0"
    $sc.Save()
    Set-PredatorLiteOwnerForNewItem $shortcutPath
    Write-Host "Created Start Menu shortcut: $shortcutPath"
}

$predatorSvc = Get-Service -Name 'AASSvc','ASMSvc','AcerLightingService','AcerServiceSvc' -ErrorAction SilentlyContinue
if ($predatorSvc) {
    $disableScript = Join-Path $InstallDir 'Disable-PredatorSense.ps1'
    if ($DisablePredatorSense) {
        if ($PSCmdlet.ShouldProcess('Acer PredatorSense', 'Disable services and preserve original startup modes')) {
            Assert-PredatorLiteProtectedItem $disableScript
            & $disableScript -Confirm:$false
        }
    } else {
        Write-Host "`n[Hint] Original PredatorSense services were detected."
        Write-Host "To avoid WMI conflicts, run: `"$disableScript`""
    }
} else {
    Write-Host "`n[Clean Windows] No original PredatorSense services found -> no Acer drivers needed (wmiacpi.inf & keyboard.inf ship with Windows)."
}

if (-not $NoLaunch) {
    if ($PSCmdlet.ShouldProcess($installedExe, 'Start-Process --tray')) {
        Assert-PredatorLiteProtectedItem $installedExe
        Start-Process -FilePath $installedExe -ArgumentList '--tray' -WorkingDirectory $InstallDir
        Write-Host "Started Predator Lite in the system tray."
    }
}
