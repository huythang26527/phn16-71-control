use std::fs;
use std::io::{self, Write};
use std::os::windows::fs::MetadataExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::{Error, Result, HRESULT};
use windows::Win32::Foundation::E_FAIL;

use crate::boot_logo::{BootLogo, BootLogoFormat};

const LOGO_FORMATS: [BootLogoFormat; 2] = [BootLogoFormat::Gif, BootLogoFormat::Jpeg];
const STAGED_IMAGE: &str = "incoming";
const REPARSE_POINT: u32 = 0x400;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// Windows identifies the active ESP independently of its volume label and drive letter.
const DISCOVER_ESP: &str = r#"
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$pc = CimCmdlets\Get-CimInstance Win32_ComputerSystem
$bios = CimCmdlets\Get-CimInstance Win32_BIOS
if ($pc.Manufacturer.Trim() -ne 'Acer' -or
    $pc.Model.Trim() -notin @('Predator PHN16-71', 'PHN16-71') -or
    $bios.SMBIOSBIOSVersion.Trim() -notin @('V1.20', '1.20')) {
    throw 'Changing the boot logo requires Acer PHN16-71 with BIOS V1.20.'
}
$partitions = @(Storage\Get-Partition | Where-Object {
    $_.IsSystem -and $_.GptType -eq '{c12a7328-f81f-11d2-ba4b-00a0c93ec93b}'
})
if ($partitions.Count -ne 1 -or $partitions[0].IsReadOnly -or $partitions[0].IsOffline) {
    throw 'Windows could not identify a single writable EFI system partition.'
}
$paths = @($partitions[0].AccessPaths | Where-Object {
    $_ -match '^\\\\\?\\Volume\{[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\}\\$'
})
if ($paths.Count -ne 1) {
    throw 'The EFI system partition has no unique volume GUID path.'
}
[Console]::Write($paths[0])
"#;

#[link(name = "kernel32")]
extern "system" {
    fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
}

pub fn install(logo: BootLogo) -> Result<()> {
    let root = system_esp()?;
    apply(&root, Some((logo.format, &logo.bytes)))
}

pub fn restore_default() -> Result<()> {
    let root = system_esp()?;
    apply(&root, None)
}

fn system_esp() -> Result<PathBuf> {
    let mut buffer = [0u16; 1024];
    let size = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if size == 0 || size >= buffer.len() {
        return Err(Error::new(
            E_FAIL,
            "Windows could not locate its system directory.",
        ));
    }
    let system_dir = PathBuf::from(String::from_utf16_lossy(&buffer[..size]));
    let powershell = system_dir.join(r"WindowsPowerShell\v1.0");
    let output = Command::new(powershell.join("powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", DISCOVER_ESP])
        .env("PSModulePath", powershell.join("Modules"))
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|err| io_error("Could not query the EFI partition", err))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let first_line = detail
            .lines()
            .next()
            .unwrap_or("Windows PowerShell failed.");
        return Err(Error::new(E_FAIL, first_line));
    }

    let path = String::from_utf8_lossy(&output.stdout);
    let path = path.trim();
    if !path.starts_with(r"\\?\Volume{") || !path.ends_with("}\\") {
        return Err(Error::new(
            E_FAIL,
            "Windows did not return an EFI volume GUID path.",
        ));
    }
    Ok(PathBuf::from(path))
}

fn apply(root: &Path, new_logo: Option<(BootLogoFormat, &[u8])>) -> Result<()> {
    let efi = root.join("EFI");
    if !check_entry(&efi, true).map_err(|err| io_error("Could not open the EFI directory", err))? {
        return Err(Error::new(E_FAIL, "The EFI directory was not found."));
    }
    let oem = efi.join("OEM");
    if !check_entry(&oem, true)
        .map_err(|err| io_error("Could not open the EFI OEM directory", err))?
    {
        if new_logo.is_none() {
            return Ok(());
        }
        fs::create_dir(&oem)
            .map_err(|err| io_error("Could not create the EFI OEM directory", err))?;
    }

    let mut existing = Vec::new();
    for format in LOGO_FORMATS {
        let name = format.filename();
        if check_entry(&oem.join(name), false)
            .map_err(|err| io_error("Could not inspect the existing boot logo", err))?
        {
            existing.push(name);
        }
    }
    if new_logo.is_none() && existing.is_empty() {
        return Ok(());
    }

    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let work = oem.join(format!(
        "PredatorLiteLogo-{}-{timestamp}",
        std::process::id()
    ));
    fs::create_dir(&work).map_err(|err| io_error("Could not stage the boot logo change", err))?;
    let staged = work.join(STAGED_IMAGE);
    let mut moved = Vec::new();
    let change = (|| -> io::Result<()> {
        if let Some((_, bytes)) = new_logo {
            let mut file = fs::File::create_new(&staged)?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        for name in existing {
            fs::rename(oem.join(name), work.join(name))?;
            moved.push(name);
        }
        if let Some((format, _)) = new_logo {
            fs::rename(&staged, oem.join(format.filename()))?;
        }
        Ok(())
    })();

    if let Err(error) = change {
        let mut rollback_error = None;
        for name in moved {
            if let Err(err) = fs::rename(work.join(name), oem.join(name)) {
                rollback_error = Some(err);
            }
        }
        let _ = fs::remove_file(&staged);
        if let Some(err) = rollback_error {
            return Err(Error::new(E_FAIL, format!(
                "Could not change the boot logo ({error}). The original files remain in {} because rollback failed ({err}).",
                work.display(),
            )));
        }
        let _ = fs::remove_dir(&work);
        return Err(io_error("Could not change the boot logo", error));
    }

    for name in moved {
        let _ = fs::remove_file(work.join(name));
    }
    let _ = fs::remove_dir(&work);
    Ok(())
}

fn check_entry(path: &Path, directory: bool) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(metadata)
            if metadata.file_attributes() & REPARSE_POINT == 0
                && if directory {
                    metadata.is_dir()
                } else {
                    metadata.is_file()
                } =>
        {
            Ok(true)
        }
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Unexpected file type at {}", path.display()),
        )),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err),
    }
}

fn io_error(action: &str, err: io::Error) -> Error {
    let code = err
        .raw_os_error()
        .map_or(E_FAIL, |code| HRESULT::from_win32(code as u32));
    Error::new(code, format!("{action}. {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TestEsp(PathBuf);

    impl TestEsp {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = std::env::temp_dir().join(format!(
                "predator-lite-test-{}-{now}-{sequence}",
                std::process::id()
            ));
            fs::create_dir(&root).unwrap();
            fs::create_dir_all(root.join("EFI/OEM")).unwrap();
            Self(root)
        }
    }

    impl Drop for TestEsp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn installs_and_restores_only_the_vendor_logo_files() {
        let esp = TestEsp::new();
        let oem = esp.0.join("EFI/OEM");
        let unrelated = oem.join("Unrelated.efi");
        fs::write(&unrelated, b"unrelated").unwrap();
        fs::write(oem.join("AcerLogo.gif"), b"old GIF").unwrap();

        apply(&esp.0, Some((BootLogoFormat::Jpeg, b"new JPEG"))).unwrap();
        assert!(!oem.join("AcerLogo.gif").exists());
        assert_eq!(fs::read(oem.join("AcerLogo.jpg")).unwrap(), b"new JPEG");

        apply(&esp.0, None).unwrap();
        assert_eq!(fs::read(&unrelated).unwrap(), b"unrelated");
        assert_eq!(fs::read_dir(oem).unwrap().count(), 1);
    }

    #[test]
    fn restores_the_original_if_a_second_logo_cannot_be_moved() {
        let esp = TestEsp::new();
        let oem = esp.0.join("EFI/OEM");
        fs::write(oem.join("AcerLogo.gif"), b"old GIF").unwrap();
        fs::write(oem.join("AcerLogo.jpg"), b"old JPEG").unwrap();
        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(oem.join("AcerLogo.jpg"))
            .unwrap();

        assert!(apply(&esp.0, Some((BootLogoFormat::Jpeg, b"new JPEG"))).is_err());
        drop(locked);

        assert_eq!(fs::read(oem.join("AcerLogo.gif")).unwrap(), b"old GIF");
        assert_eq!(fs::read(oem.join("AcerLogo.jpg")).unwrap(), b"old JPEG");
        assert_eq!(fs::read_dir(oem).unwrap().count(), 2);
    }
}
