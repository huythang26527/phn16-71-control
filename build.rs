use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR missing"));
    let ico_path = out_dir.join("predator.ico");
    let manifest_path = out_dir.join("predator-lite.manifest");
    let rc_path = out_dir.join("predator.rc");
    let res_path = out_dir.join("predator.res");

    fs::write(&ico_path, build_multi_ico(&[16, 32, 48])).expect("Failed to write predator.ico");
    fs::write(&manifest_path, MANIFEST_XML).expect("Failed to write manifest");
    fs::write(&rc_path, RC_SCRIPT).expect("Failed to write predator.rc");

    let rc_exe = find_rc_exe().expect(
        "Could not locate Windows SDK rc.exe. Install Windows 10/11 SDK or set RC env var.",
    );

    let output = Command::new(&rc_exe)
        .current_dir(&out_dir)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg(&rc_path)
        .output()
        .expect("Failed to execute rc.exe");

    if !output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        panic!("rc.exe failed ({}):\n{}\n{}", output.status, stdout, stderr);
    }

    println!("cargo:rustc-link-arg-bin=predator-lite={}", res_path.display());
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Some(rc_env) = env::var_os("RC") {
        let p = PathBuf::from(rc_env);
        if p.is_file() {
            return Some(p);
        }
    }

    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            let candidate = dir.join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let arch_dir = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86") => "x86",
        Ok("aarch64") => "arm64",
        _ => "x64",
    };

    let pf86 = env::var("ProgramFiles(x86)")
        .unwrap_or_else(|_| r"C:\Program Files (x86)".to_string());
    let kits_bin = Path::new(&pf86).join(r"Windows Kits\10\bin");
    if let Ok(entries) = fs::read_dir(&kits_bin) {
        let mut versions: Vec<String> = entries
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().into_string().ok())
            .filter(|name| name.starts_with("10."))
            .collect();
        versions.sort();
        for ver in versions.into_iter().rev() {
            let candidate = kits_bin.join(&ver).join(arch_dir).join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

fn build_multi_ico(sizes: &[u32]) -> Vec<u8> {
    let mut dibs: Vec<Vec<u8>> = Vec::with_capacity(sizes.len());
    for &sz in sizes {
        dibs.push(build_ico_dib(sz));
    }

    let count = sizes.len() as u16;
    let mut ico = Vec::new();
    // ICONDIR header
    ico.extend_from_slice(&0u16.to_le_bytes());
    ico.extend_from_slice(&1u16.to_le_bytes());
    ico.extend_from_slice(&count.to_le_bytes());

    let mut offset = 6u32 + (sizes.len() as u32) * 16;
    for (&sz, dib) in sizes.iter().zip(dibs.iter()) {
        let dim = if sz >= 256 { 0u8 } else { sz as u8 };
        ico.push(dim); // bWidth
        ico.push(dim); // bHeight
        ico.push(0); // bColorCount
        ico.push(0); // bReserved
        ico.extend_from_slice(&1u16.to_le_bytes()); // wPlanes
        ico.extend_from_slice(&32u16.to_le_bytes()); // wBitCount
        ico.extend_from_slice(&(dib.len() as u32).to_le_bytes()); // dwBytesInRes
        ico.extend_from_slice(&offset.to_le_bytes()); // dwImageOffset
        offset += dib.len() as u32;
    }

    for dib in dibs {
        ico.extend_from_slice(&dib);
    }
    ico
}

fn build_ico_dib(size: u32) -> Vec<u8> {
    let w = size as usize;
    let h = size as usize;
    let and_row_bytes = (w.div_ceil(32)) * 4;
    let mut dib = Vec::with_capacity(40 + w * h * 4 + and_row_bytes * h);

    // BITMAPINFOHEADER (biHeight = 2 * h for XOR + AND masks)
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(size as i32).to_le_bytes());
    dib.extend_from_slice(&((size * 2) as i32).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    dib.extend_from_slice(&((w * h * 4) as u32).to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());

    let mut alphas = vec![0u8; w * h];
    // XOR pixel mask is bottom-up
    for y in (0..h).rev() {
        for x in 0..w {
            let bgra = sample_emblem_bgra(x, y, w);
            alphas[y * w + x] = bgra[3];
            dib.extend_from_slice(&bgra);
        }
    }

    // AND mask (1 bit/px, 1 = transparent, 0 = opaque), bottom-up
    for y in (0..h).rev() {
        let mut row = vec![0u8; and_row_bytes];
        for x in 0..w {
            if alphas[y * w + x] == 0 {
                row[x / 8] |= 1 << (7 - (x % 8));
            }
        }
        dib.extend_from_slice(&row);
    }

    dib
}

fn sample_emblem_bgra(x: usize, y: usize, size: usize) -> [u8; 4] {
    let s = size as f32;
    let nx = (x as f32 + 0.5) / s;
    let ny = (y as f32 + 0.5) / s;

    // Outer rounded badge bounds
    let pad = 0.0625;
    let min_c = pad;
    let max_c = 1.0 - pad;
    if nx < min_c || nx > max_c || ny < min_c || ny > max_c {
        return [0, 0, 0, 0];
    }

    // Rounded corners (radius ~ 2/32 beyond inner box)
    let r = 0.095;
    let dx = if nx < min_c + r {
        (min_c + r) - nx
    } else if nx > max_c - r {
        nx - (max_c - r)
    } else {
        0.0
    };
    let dy = if ny < min_c + r {
        (min_c + r) - ny
    } else if ny > max_c - r {
        ny - (max_c - r)
    } else {
        0.0
    };
    if dx * dx + dy * dy > r * r {
        return [0, 0, 0, 0];
    }

    let px = 1.0 / s;
    let border_t = px.max(0.045);
    let near_edge = (nx - min_c) < border_t
        || (max_c - nx) < border_t
        || (ny - min_c) < border_t
        || (max_c - ny) < border_t
        || (dx > 0.0 && dy > 0.0 && (dx * dx + dy * dy).sqrt() > (r - border_t));

    // BGRA bytes: cyan #00B4D8 -> [0xD8, 0xB4, 0x00, 0xFF]
    let cyan = [0xD8, 0xB4, 0x00, 0xFF];
    // White-ice #EBF0F8 -> [0xF8, 0xF0, 0xEB, 0xFF]
    let ice = [0xF8, 0xF0, 0xEB, 0xFF];
    // Dark slate #14171D -> [0x1D, 0x17, 0x14, 0xFF]
    let dark = [0x1D, 0x17, 0x14, 0xFF];

    if near_edge {
        return cyan;
    }

    // Sharp stylized 'P'
    let stem = (0.28..=0.406).contains(&nx) && (0.218..=0.781).contains(&ny);
    let top_bar = (0.28..=0.687).contains(&nx) && (0.218..=0.344).contains(&ny);
    let mid_bar = (0.28..=0.687).contains(&nx) && (0.437..=0.562).contains(&ny);
    let right_arc = (0.593..=0.718).contains(&nx) && (0.25..=0.531).contains(&ny);

    if stem || top_bar || mid_bar || right_arc {
        if (0.312..=0.375).contains(&nx) || (0.25..=0.312).contains(&ny) {
            ice
        } else {
            cyan
        }
    } else {
        dark
    }
}

const MANIFEST_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="1.0.0.0" processorArchitecture="amd64" name="PredatorLite" type="win32"/>
  <description>Predator Lite - Acer PHN16-71 Control</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
    </application>
  </compatibility>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="amd64" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </windowsSettings>
  </application>
</assembly>
"#;

const RC_SCRIPT: &str = r#"1 ICON "predator.ico"
1 24 "predator-lite.manifest"

1 VERSIONINFO
FILEVERSION 1,0,0,0
PRODUCTVERSION 1,0,0,0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "Predator Lite\0"
            VALUE "FileDescription", "Predator Lite (Acer PHN16-71 Control)\0"
            VALUE "FileVersion", "1.0.0.0\0"
            VALUE "InternalName", "predator-lite\0"
            VALUE "OriginalFilename", "predator-lite.exe\0"
            VALUE "ProductName", "Predator Lite\0"
            VALUE "ProductVersion", "1.0.0.0\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#;
