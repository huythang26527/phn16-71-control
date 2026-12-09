[CmdletBinding()]
param(
    [string]$OutputDirectory,
    [ValidatePattern('^[0-9A-Fa-f]{40}$')]
    [string]$SigningThumbprint,
    [uri]$TimestampServer
)

$ErrorActionPreference = 'Stop'

function Assert-NoBuildPaths([string]$FilePath, [string[]]$Prefixes) {
    $bytes = [IO.File]::ReadAllBytes($FilePath)
    $strings = @(
        [Text.Encoding]::UTF8.GetString($bytes)
        [Text.Encoding]::Unicode.GetString($bytes)
        [Text.Encoding]::Unicode.GetString($bytes, 1, $bytes.Length - 1)
    )
    foreach ($prefix in $Prefixes) {
        foreach ($decoded in $strings) {
            if ($decoded.IndexOf($prefix, [StringComparison]::OrdinalIgnoreCase) -ge 0) {
                throw 'PE audit failed: the binary contains a local build path.'
            }
        }
    }
}

function Copy-DependencyNotices($Metadata, [string]$Directory) {
    New-Item -ItemType Directory -Path $Directory | Out-Null
    $dependencies = $Metadata.packages | Where-Object { $_.id -ne $Metadata.resolve.root } | Sort-Object name, version
    $index = foreach ($dependency in $dependencies) {
        $sourceDirectory = Split-Path -LiteralPath $dependency.manifest_path
        $packageName = "$($dependency.name)-$($dependency.version)"
        $packageDirectory = Join-Path $Directory $packageName
        $noticeFiles = @(Get-ChildItem -LiteralPath $sourceDirectory -File | Where-Object {
            $_.Name -match '^(LICENSE|LICENCE|COPYING|NOTICE|UNLICENSE|COPYRIGHT)([._-]|$)'
        })
        if ($dependency.license_file) {
            $licensePath = Join-Path $sourceDirectory $dependency.license_file
            $noticeFiles += Get-Item -LiteralPath $licensePath
        }
        if (-not $noticeFiles) { throw "No license or notice files found for $packageName" }

        New-Item -ItemType Directory -Path $packageDirectory | Out-Null
        $noticeFiles | Sort-Object FullName -Unique | ForEach-Object {
            Copy-Item -LiteralPath $_.FullName -Destination $packageDirectory
        }
        "$packageName ($($dependency.license))"
    }
    Set-Content -LiteralPath (Join-Path $Directory 'INDEX.txt') -Value $index -Encoding UTF8
}

$projectRoot = Split-Path -Path $PSScriptRoot -Parent
$cargoBin = Join-Path $env:USERPROFILE '.cargo\bin'
$target = 'x86_64-pc-windows-msvc'
$originalRustFlags = $env:CARGO_ENCODED_RUSTFLAGS
$originalPath = $env:PATH
$tempRoot = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
$scratch = Join-Path $tempRoot ('predator-lite-release-' + [Guid]::NewGuid().ToString('N'))
$targetDirectory = Join-Path $scratch 'target'
$packageDirectory = Join-Path $scratch 'PredatorLite'
$signingCertificate = $null
if ($TimestampServer -and -not $SigningThumbprint) {
    throw '-TimestampServer requires -SigningThumbprint.'
}
if ($SigningThumbprint) {
    $signingCertificate = Get-ChildItem -Path 'Cert:\CurrentUser\My', 'Cert:\LocalMachine\My' -CodeSigningCert |
        Where-Object { $_.Thumbprint -eq $SigningThumbprint -and $_.HasPrivateKey } | Select-Object -First 1
    if (-not $signingCertificate) { throw 'The specified code-signing certificate with a private key was not found.' }

    $chain = New-Object Security.Cryptography.X509Certificates.X509Chain
    try {
        if (-not $chain.Build($signingCertificate) -or $chain.ChainElements.Count -lt 2) {
            throw 'The specified code-signing certificate needs a trusted issuer and valid certificate chain.'
        }
    } finally {
        $chain.Dispose()
    }
}

$outputPath = if ($OutputDirectory) {
    $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutputDirectory)
}
Push-Location -LiteralPath $projectRoot
try {
    if ((Test-Path -LiteralPath $cargoBin) -and ($env:PATH -notlike "*$cargoBin*")) {
        $env:PATH = "$cargoBin;$env:PATH"
    }
    $metadataJson = cargo metadata --locked --format-version 1 --filter-platform $target
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed with exit code $LASTEXITCODE" }
    $metadata = $metadataJson | ConvertFrom-Json
    if (-not $outputPath) {
        $version = ($metadata.packages | Where-Object { $_.id -eq $metadata.resolve.root }).version
        $outputPath = Join-Path $projectRoot "dist\PredatorLite-$version"
    }
    if (Test-Path -LiteralPath $outputPath) {
        throw "Output directory already exists. Choose a new -OutputDirectory: $outputPath"
    }

    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $cargoHome = [IO.Path]::GetFullPath($cargoHome)
    $rustFlags = @('-C', 'target-feature=+crt-static', '-C', 'link-arg=/PDBALTPATH:%_PDB%')
    $buildPaths = @{}
    $buildPaths[$env:USERPROFILE] = '/build/user'
    $buildPaths[$cargoHome] = '/build/cargo'
    $buildPaths[$projectRoot] = '/build/source'
    $buildPaths[$scratch] = '/build/work'
    $localPrefixes = foreach ($path in ($buildPaths.Keys | Sort-Object Length)) {
        foreach ($prefix in (@($path, $path.Replace('\', '/')) | Select-Object -Unique)) {
            $rustFlags += "--remap-path-prefix=$prefix=$($buildPaths[$path])"
            $prefix
        }
    }
    $env:CARGO_ENCODED_RUSTFLAGS = $rustFlags -join [char]0x1f

    Write-Host '=== [1/4] Running cargo test ==='
    cargo test --locked --target $target --target-dir $targetDirectory
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed with exit code $LASTEXITCODE" }

    Write-Host "`n=== [2/4] Building release binary (static CRT + embedded resources) ==="
    cargo build --locked --release --target $target --target-dir $targetDirectory
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed with exit code $LASTEXITCODE" }

    $exePath = Join-Path $targetDirectory "$target\release\predator-lite.exe"
    if (-not (Test-Path -LiteralPath $exePath -PathType Leaf)) { throw "Release binary not found: $exePath" }
    Assert-NoBuildPaths -FilePath $exePath -Prefixes $localPrefixes

    Write-Host "`n=== [3/4] Auditing PE Imports & Resources ==="
    if (-not ('PeAudit' -as [type])) {
        Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;

public static class PeAudit {
    private struct Section {
        public uint Va;
        public uint VSize;
        public uint RawPtr;
        public uint RawSize;
    }

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr LoadLibraryExW(string lpLibFileName, IntPtr hFile, uint dwFlags);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool FreeLibrary(IntPtr hModule);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr FindResourceW(IntPtr hModule, IntPtr lpName, IntPtr lpType);

    private static int RvaToOffset(Section[] sections, uint rva) {
        for (int i = 0; i < sections.Length; i++) {
            uint span = Math.Max(sections[i].VSize, sections[i].RawSize);
            if (rva >= sections[i].Va && rva < sections[i].Va + span) {
                return (int)(sections[i].RawPtr + (rva - sections[i].Va));
            }
        }
        return -1;
    }

    public static string[] GetImportedDlls(string path) {
        byte[] data = File.ReadAllBytes(path);
        int e_lfanew = BitConverter.ToInt32(data, 0x3C);
        int optOffset = e_lfanew + 24;
        ushort magic = BitConverter.ToUInt16(data, optOffset);
        if (magic != 0x20B) {
            throw new InvalidOperationException("Expected PE32+ binary, got magic 0x" + magic.ToString("X"));
        }
        int numSections = BitConverter.ToUInt16(data, e_lfanew + 6);
        int optSize = BitConverter.ToUInt16(data, e_lfanew + 20);
        int importRva = BitConverter.ToInt32(data, optOffset + 120);
        int importSize = BitConverter.ToInt32(data, optOffset + 124);
        if (importRva == 0 || importSize == 0) {
            return new string[0];
        }

        int secTable = optOffset + optSize;
        Section[] sections = new Section[numSections];
        for (int i = 0; i < numSections; i++) {
            int off = secTable + i * 40;
            sections[i].VSize = BitConverter.ToUInt32(data, off + 8);
            sections[i].Va = BitConverter.ToUInt32(data, off + 12);
            sections[i].RawSize = BitConverter.ToUInt32(data, off + 16);
            sections[i].RawPtr = BitConverter.ToUInt32(data, off + 20);
        }

        int descOff = RvaToOffset(sections, (uint)importRva);
        if (descOff < 0) throw new InvalidOperationException("Cannot map import table RVA");

        var dlls = new List<string>();
        while (descOff + 20 <= data.Length) {
            uint origFirstThunk = BitConverter.ToUInt32(data, descOff);
            uint nameRva = BitConverter.ToUInt32(data, descOff + 12);
            uint firstThunk = BitConverter.ToUInt32(data, descOff + 16);
            if (origFirstThunk == 0 && nameRva == 0 && firstThunk == 0) break;

            int nameOff = RvaToOffset(sections, nameRva);
            if (nameOff >= 0 && nameOff < data.Length) {
                int end = nameOff;
                while (end < data.Length && data[end] != 0) end++;
                dlls.Add(Encoding.ASCII.GetString(data, nameOff, end - nameOff));
            }
            descOff += 20;
        }
        return dlls.ToArray();
    }

    public static bool HasResource(string path, int typeId, int resId) {
        const uint LOAD_LIBRARY_AS_DATAFILE = 0x00000002;
        IntPtr hMod = LoadLibraryExW(path, IntPtr.Zero, LOAD_LIBRARY_AS_DATAFILE);
        if (hMod == IntPtr.Zero) return false;
        try {
            IntPtr hRes = FindResourceW(hMod, new IntPtr(resId), new IntPtr(typeId));
            return hRes != IntPtr.Zero;
        } finally {
            FreeLibrary(hMod);
        }
    }
}
'@
    }

    $imports = [PeAudit]::GetImportedDlls($exePath)
    Write-Host ("Imported DLLs ({0}): {1}" -f $imports.Count, ($imports -join ', '))
    $forbidden = $imports | Where-Object { $_ -match '^(?i)(vcruntime|msvcp|api-ms-win-crt)' }
    if ($forbidden) {
        throw "PE audit FAILED: found forbidden CRT DLL imports: $($forbidden -join ', ')"
    }
    Write-Host 'PE Import Audit: PASS (0 VCRUNTIME/MSVCP/api-ms-win-crt dependencies)'

    $hasGroupIcon = [PeAudit]::HasResource($exePath, 14, 1)
    $hasManifest  = [PeAudit]::HasResource($exePath, 24, 1)
    $hasVersion   = [PeAudit]::HasResource($exePath, 16, 1)
    Write-Host "PE Resources: RT_GROUP_ICON=$hasGroupIcon | RT_MANIFEST=$hasManifest | RT_VERSION=$hasVersion"
    if (-not ($hasGroupIcon -and $hasManifest -and $hasVersion)) {
        throw 'PE Resource Audit FAILED: missing embedded icon, manifest, or version info'
    }

    Write-Host '=== [4/4] Assembling the release archive ==='
    New-Item -ItemType Directory -Path $packageDirectory | Out-Null
    Copy-Item -LiteralPath $exePath -Destination $packageDirectory
    Copy-Item -LiteralPath (Join-Path $projectRoot 'LICENSE'), (Join-Path $projectRoot 'README.md') -Destination $packageDirectory
    $docsDirectory = Join-Path $packageDirectory 'docs'
    New-Item -ItemType Directory -Path $docsDirectory | Out-Null
    Copy-Item -LiteralPath (Join-Path $projectRoot 'docs\wmi_protocol.md') -Destination $docsDirectory
    $helpers = @(
        'Install.cmd', 'Install.ps1', 'Uninstall.cmd', 'Uninstall.ps1',
        'install-paths.ps1', 'autostart-task.ps1', 'disable-predatorsense.ps1', 'restore-predatorsense.ps1'
    )
    foreach ($helper in $helpers) {
        Copy-Item -LiteralPath (Join-Path $PSScriptRoot $helper) -Destination $packageDirectory
    }
    Copy-DependencyNotices -Metadata $metadata -Directory (Join-Path $packageDirectory 'ThirdPartyLicenses')

    if ($signingCertificate) {
        $signingParameters = @{
            Certificate = $signingCertificate
            HashAlgorithm = 'SHA256'
            IncludeChain = 'NotRoot'
        }
        if ($TimestampServer) { $signingParameters.TimestampServer = $TimestampServer.AbsoluteUri }
        foreach ($file in (Get-ChildItem -LiteralPath $packageDirectory -File | Where-Object { $_.Extension -in '.exe', '.ps1' })) {
            Set-AuthenticodeSignature -LiteralPath $file.FullName @signingParameters | Out-Null
            $signature = Get-AuthenticodeSignature -LiteralPath $file.FullName
            if ($signature.Status -ne 'Valid' -or $signature.SignerCertificate.Thumbprint -ne $SigningThumbprint) {
                throw "Authenticode verification failed for $($file.Name): $($signature.Status)"
            }
            if ($TimestampServer -and -not $signature.TimeStamperCertificate) {
                throw "Authenticode timestamp failed for $($file.Name)."
            }
        }
    } else {
        Write-Warning 'This archive contains an unsigned executable and unsigned PowerShell scripts.'
    }

    $checksums = Get-ChildItem -LiteralPath $packageDirectory -File -Recurse | Sort-Object FullName | ForEach-Object {
        $relativePath = $_.FullName.Substring($packageDirectory.Length + 1).Replace('\', '/')
        '{0}  {1}' -f (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant(), $relativePath
    }
    Set-Content -LiteralPath (Join-Path $packageDirectory 'SHA256SUMS.txt') -Value $checksums -Encoding ASCII
    $archivePath = Join-Path $scratch 'PredatorLite.zip'
    Compress-Archive -LiteralPath $packageDirectory -DestinationPath $archivePath
    $archiveHash = (Get-FileHash -LiteralPath $archivePath -Algorithm SHA256).Hash.ToLowerInvariant()
    [void][IO.Directory]::CreateDirectory((Split-Path -Parent $outputPath))
    New-Item -ItemType Directory -Path $outputPath | Out-Null
    Copy-Item -LiteralPath $archivePath -Destination $outputPath
    Set-Content -LiteralPath (Join-Path $outputPath 'SHA256SUMS.txt') -Value "$archiveHash  PredatorLite.zip" -Encoding ASCII
    Write-Host "Release archive and checksum written to $outputPath"
} finally {
    Pop-Location
    $env:CARGO_ENCODED_RUSTFLAGS = $originalRustFlags
    $env:PATH = $originalPath
    $scratchPath = [IO.Path]::GetFullPath($scratch)
    if ($scratchPath.StartsWith($tempRoot, [StringComparison]::OrdinalIgnoreCase) -and (Test-Path -LiteralPath $scratchPath)) {
        Remove-Item -LiteralPath $scratchPath -Recurse -Force
    }
}
