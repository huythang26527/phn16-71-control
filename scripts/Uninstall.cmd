@echo off
setlocal DisableDelayedExpansion
rem For uninstall options, run Uninstall.ps1 from an elevated PowerShell.
set "PREDATOR_LITE_SCRIPT_DIR=%~dp0"
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -Command "$ErrorActionPreference = 'Stop'; $scriptPath = Join-Path $env:PREDATOR_LITE_SCRIPT_DIR 'Uninstall.ps1'; $quotedPath = [char]34 + $scriptPath + [char]34; $process = Start-Process -FilePath (Join-Path $PSHOME 'powershell.exe') -ArgumentList '-NoProfile', '-File', $quotedPath -Verb RunAs -Wait -PassThru; exit $process.ExitCode"
set "PREDATOR_LITE_EXIT_CODE=%ERRORLEVEL%"
echo.
pause
exit /b %PREDATOR_LITE_EXIT_CODE%
