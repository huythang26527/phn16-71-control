$predatorLiteTaskName = 'PredatorLite'
$predatorLiteTaskDescription = 'Predator Lite autostart (explicitly enabled)'
$predatorLiteTrustedOwners = @(
    'S-1-5-18',       # Local System
    'S-1-5-32-544',   # Built-in Administrators
    'S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464' # TrustedInstaller
)
$predatorLiteCoreServices = @('AASSvc', 'ASMSvc', 'AcerLightingService', 'AcerServiceSvc', 'ADESvc', 'AcerDeviceEnablingServiceV2')
$predatorLiteAssistantServices = @('AcerQAAgentSvis', 'AcerCCAgentSvis')
$predatorLiteAcerServices = $predatorLiteCoreServices + $predatorLiteAssistantServices

function Assert-PredatorLitePlainItem([string]$Path, [switch]$Directory) {
    $item = Get-Item -LiteralPath $Path -Force
    if (($item.PSIsContainer -ne $Directory.IsPresent) -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Unexpected file type or reparse point: $Path"
    }
}

function Assert-PredatorLiteProtectedItem([string]$Path, [switch]$Directory, [switch]$AllowChildCreation) {
    Assert-PredatorLitePlainItem $Path -Directory:$Directory
    $acl = Get-Acl -LiteralPath $Path
    $sidType = [Security.Principal.SecurityIdentifier]
    if ($acl.GetOwner($sidType).Value -notin $predatorLiteTrustedOwners) {
        throw "A protected Windows account must own: $Path"
    }

    $rightsType = [Security.AccessControl.FileSystemRights]
    # Include generic write/all and rights that can replace an item or its ACL.
    $unsafeRights = 0x50000000 -bor $rightsType::Delete -bor $rightsType::DeleteSubdirectoriesAndFiles -bor $rightsType::ChangePermissions -bor $rightsType::TakeOwnership
    if (-not $AllowChildCreation) {
        $unsafeRights = $unsafeRights -bor $rightsType::Write
    }
    foreach ($rule in $acl.GetAccessRules($true, $true, $sidType)) {
        $inheritOnly = $rule.PropagationFlags -band [Security.AccessControl.PropagationFlags]::InheritOnly
        if (-not $inheritOnly -and $rule.AccessControlType -eq 'Allow' -and
            $rule.IdentityReference.Value -notin $predatorLiteTrustedOwners -and
            ($rule.FileSystemRights -band $unsafeRights)) {
            throw "A non-administrator has write access to: $Path"
        }
    }
}

function Set-PredatorLiteOwnerForNewItem([string]$Path, [switch]$Directory, [switch]$AllowChildCreation) {
    Assert-PredatorLitePlainItem $Path -Directory:$Directory
    $acl = Get-Acl -LiteralPath $Path
    $owner = $acl.GetOwner([Security.Principal.SecurityIdentifier])
    if ($owner.Value -notin $predatorLiteTrustedOwners) {
        if ($owner -ne [Security.Principal.WindowsIdentity]::GetCurrent().User) {
            throw "Unexpected owner for newly installed item: $Path"
        }
        $administrators = [Security.Principal.SecurityIdentifier]::new('S-1-5-32-544')
        $acl.SetOwner($administrators)
        Set-Acl -LiteralPath $Path -AclObject $acl
    }
    Assert-PredatorLiteProtectedItem $Path -Directory:$Directory -AllowChildCreation:$AllowChildCreation
}

function Get-PredatorLiteInstallDir([string]$RequestedDir) {
    if (-not [Environment]::Is64BitProcess) {
        throw 'Run this script in 64-bit PowerShell.'
    }
    $programFiles = [Environment]::GetFolderPath([Environment+SpecialFolder]::ProgramFiles)
    if (-not $programFiles) {
        throw 'Windows Program Files could not be located.'
    }
    $directory = Join-Path $programFiles 'PredatorLite'
    if ($RequestedDir -and ([IO.Path]::GetFullPath($RequestedDir).TrimEnd('\') -ine $directory)) {
        throw "Predator Lite installs only to $directory."
    }
    Assert-PredatorLiteProtectedItem $programFiles -Directory
    if (Test-Path -LiteralPath $directory) {
        Assert-PredatorLiteProtectedItem $directory -Directory
    }
    return $directory
}

function Get-PredatorLiteDataDir {
    $programData = [Environment]::GetFolderPath([Environment+SpecialFolder]::CommonApplicationData)
    if (-not $programData) {
        throw 'Windows ProgramData could not be located.'
    }
    Assert-PredatorLiteProtectedItem $programData -Directory -AllowChildCreation
    $directory = Join-Path $programData 'PredatorLite'
    if (Test-Path -LiteralPath $directory) {
        Assert-PredatorLiteProtectedItem $directory -Directory -AllowChildCreation
    }
    return $directory
}

function Get-PredatorLiteShortcutPath {
    $directory = [Environment]::GetFolderPath([Environment+SpecialFolder]::CommonPrograms)
    try {
        Assert-PredatorLiteProtectedItem $directory -Directory
        $shortcutPath = Join-Path $directory 'Predator Lite.lnk'
        if (Test-Path -LiteralPath $shortcutPath) {
            Assert-PredatorLiteProtectedItem $shortcutPath
        }
        return $shortcutPath
    } catch {
        Write-Warning 'Skipped the Start Menu shortcut because its folder or existing file is not protected.'
    }
}

function Read-PredatorLiteServiceBackup([string]$Path) {
    $backup = [ordered]@{}
    if (-not (Test-Path -LiteralPath $Path)) {
        return $backup
    }
    Assert-PredatorLiteProtectedItem $Path
    $document = Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json
    if ($document -isnot [pscustomobject]) {
        throw "Invalid PredatorSense service backup: $Path"
    }
    foreach ($entry in $document.PSObject.Properties) {
        if ($entry.Name -notin $predatorLiteAcerServices -or $entry.Value -isnot [string] -or
            $entry.Value -cnotin @('Auto', 'Manual', 'Disabled')) {
            throw "Unexpected service or startup mode in the PredatorSense backup: $Path"
        }
        $backup[$entry.Name] = $entry.Value
    }
    return $backup
}

function Lock-PredatorLiteServiceBackup {
    $lock = [Threading.Mutex]::new($false, 'Global\PredatorLiteAcerServiceState')
    try {
        if (-not $lock.WaitOne(0)) {
            throw 'Another Predator Lite service operation is in progress.'
        }
    } catch [Threading.AbandonedMutexException] {
        # An interrupted operation left the lock; the previous backup is still on disk.
    } catch {
        $lock.Dispose()
        throw
    }
    return $lock
}
