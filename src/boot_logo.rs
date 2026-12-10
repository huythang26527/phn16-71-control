use std::ffi::OsString;
use std::fs::File;
use std::io::Read;
use std::mem::size_of;
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr::null;

use windows::core::{w, Error, Interface, Result, PROPVARIANT, PWSTR};
use windows::Win32::Foundation::{E_FAIL, E_INVALIDARG, HWND, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICGifDecoder, CLSID_WICImagingFactory, CLSID_WICJpegDecoder, CLSID_WICJpegEncoder,
    GUID_WICPixelFormat24bppBGR, IWICBitmapDecoder, IWICBitmapEncoder, IWICImagingFactory,
    IWICPixelFormatInfo, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
    COINIT_APARTMENTTHREADED, STREAM_SEEK_END, STREAM_SEEK_SET,
};
use windows::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, GetOpenFileNameW, OFN_ENABLESIZING, OFN_EXPLORER, OFN_FILEMUSTEXIST,
    OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::Shell::SHCreateMemStream;

const MAX_BYTES: usize = 35_000_000;
const MAX_WIDTH: u32 = 1024;
const MAX_HEIGHT: u32 = 640;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootLogoFormat {
    Jpeg,
    Gif,
}

impl BootLogoFormat {
    pub fn filename(self) -> &'static str {
        match self {
            Self::Jpeg => "AcerLogo.jpg",
            Self::Gif => "AcerLogo.gif",
        }
    }
}

#[derive(Debug)]
pub struct BootLogo {
    pub format: BootLogoFormat,
    pub bytes: Vec<u8>,
}

pub fn choose_image(hwnd: HWND) -> Result<Option<PathBuf>> {
    let mut path = vec![0u16; 32_768];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: w!("Boot logo images (*.jpg, *.jpeg, *.gif)\0*.jpg;*.jpeg;*.gif\0"),
        nFilterIndex: 1,
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        lpstrTitle: w!("Choose a boot logo"),
        Flags: OFN_EXPLORER
            | OFN_ENABLESIZING
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR,
        ..Default::default()
    };

    if !unsafe { GetOpenFileNameW(&mut dialog) }.as_bool() {
        return match unsafe { CommDlgExtendedError() }.0 {
            0 => Ok(None),
            code => Err(Error::new(
                E_FAIL,
                format!("The boot logo file picker failed (0x{code:04X})."),
            )),
        };
    }

    let length = path
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(path.len());
    Ok(Some(PathBuf::from(OsString::from_wide(&path[..length]))))
}

pub fn read_image(path: &Path) -> Result<BootLogo> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| file.take(MAX_BYTES as u64).read_to_end(&mut bytes))
        .map_err(|err| Error::new(E_FAIL, format!("Could not read the boot logo. {err}")))?;
    let (format, normalized) = validate_image(&bytes)?;
    Ok(BootLogo {
        format,
        bytes: normalized.unwrap_or(bytes),
    })
}

fn validate_image(bytes: &[u8]) -> Result<(BootLogoFormat, Option<Vec<u8>>)> {
    if bytes.len() >= MAX_BYTES {
        return Err(Error::new(
            E_INVALIDARG,
            "The boot logo must be under 35 MB.",
        ));
    }

    let bad_contents = || Error::new(E_INVALIDARG, "Choose a complete JPEG or GIF image.");
    let (format, codec, canvas) = if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        let size = bytes.get(6..10).ok_or_else(bad_contents)?;
        if !bytes.ends_with(&[0x3b]) {
            return Err(bad_contents());
        }
        let width = u16::from_le_bytes([size[0], size[1]]) as u32;
        let height = u16::from_le_bytes([size[2], size[3]]) as u32;
        validate_dimensions(width, height)?;
        (
            BootLogoFormat::Gif,
            CLSID_WICGifDecoder,
            Some((width, height)),
        )
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) && bytes.ends_with(&[0xff, 0xd9]) {
        (BootLogoFormat::Jpeg, CLSID_WICJpegDecoder, None)
    } else {
        return Err(bad_contents());
    };
    let normalize_jpeg = format == BootLogoFormat::Jpeg && !is_single_scan_baseline(bytes);

    let _com = ComInitialization::new()?;
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let decoder: IWICBitmapDecoder = CoCreateInstance(&codec, None, CLSCTX_INPROC_SERVER)?;
        decoder
            .Initialize(&stream, WICDecodeMetadataCacheOnLoad)
            .map_err(|_| bad_contents())?;
        let frame_count = decoder.GetFrameCount().map_err(|_| bad_contents())?;
        if frame_count == 0 || (format == BootLogoFormat::Jpeg && frame_count != 1) {
            return Err(bad_contents());
        }

        let mut pixels = Vec::new();
        for index in 0..frame_count {
            let frame = decoder.GetFrame(index).map_err(|_| bad_contents())?;
            let (mut width, mut height) = (0, 0);
            frame
                .GetSize(&mut width, &mut height)
                .map_err(|_| bad_contents())?;
            validate_dimensions(width, height)?;
            if let Some((canvas_width, canvas_height)) = canvas {
                let metadata = frame.GetMetadataQueryReader().map_err(|_| bad_contents())?;
                let mut offset_x = PROPVARIANT::default();
                let mut offset_y = PROPVARIANT::default();
                metadata
                    .GetMetadataByName(w!("/imgdesc/Left"), &mut offset_x)
                    .map_err(|_| bad_contents())?;
                metadata
                    .GetMetadataByName(w!("/imgdesc/Top"), &mut offset_y)
                    .map_err(|_| bad_contents())?;
                let x = u32::from(u16::try_from(&offset_x).map_err(|_| bad_contents())?);
                let y = u32::from(u16::try_from(&offset_y).map_err(|_| bad_contents())?);
                if x + width > canvas_width || y + height > canvas_height {
                    return Err(bad_contents());
                }
            }
            let format_id = frame.GetPixelFormat()?;
            let info: IWICPixelFormatInfo = factory.CreateComponentInfo(&format_id)?.cast()?;
            if info.GetBitsPerPixel()? >= 32 {
                return Err(Error::new(
                    E_INVALIDARG,
                    "The boot logo must use fewer than 32 bits per pixel.",
                ));
            }

            let converter = factory.CreateFormatConverter()?;
            converter
                .Initialize(
                    &frame,
                    &GUID_WICPixelFormat24bppBGR,
                    WICBitmapDitherTypeNone,
                    None,
                    0.0,
                    WICBitmapPaletteTypeCustom,
                )
                .map_err(|_| bad_contents())?;
            let stride = width * 3;
            pixels.resize((stride * height) as usize, 0);
            converter
                .CopyPixels(null(), stride, &mut pixels)
                .map_err(|_| bad_contents())?;
            if normalize_jpeg {
                return Ok((format, Some(encode_baseline_jpeg(width, height, &pixels)?)));
            }
        }
        Ok((format, None))
    }
}

// JPEG markers before the scan are length-prefixed. Within the scan, 0xff is stuffed or
// introduces a restart or end marker. Other markers mean the original needs normalization.
fn is_single_scan_baseline(bytes: &[u8]) -> bool {
    let Some(mut remaining) = bytes.strip_prefix(&[0xff, 0xd8]) else {
        return false;
    };
    let mut baseline_frame = false;
    while let Some(after_prefix) = remaining.strip_prefix(&[0xff]) {
        let Some(marker_pos) = after_prefix.iter().position(|&byte| byte != 0xff) else {
            return false;
        };
        let marker = after_prefix[marker_pos];
        let segment = &after_prefix[marker_pos + 1..];
        let [high, low, ..] = segment else {
            return false;
        };
        let length = usize::from(u16::from_be_bytes([*high, *low]));
        if length < 2 || length > segment.len() {
            return false;
        }
        remaining = &segment[length..];

        match marker {
            0xc0 if !baseline_frame => baseline_frame = true,
            0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => return false,
            0xda => {
                if !baseline_frame {
                    return false;
                }
                let mut marker_prefix = false;
                for (i, &byte) in remaining.iter().enumerate() {
                    if !marker_prefix {
                        marker_prefix = byte == 0xff;
                        continue;
                    }
                    match byte {
                        0xff => {}
                        0x00 | 0xd0..=0xd7 => marker_prefix = false,
                        0xd9 => return i + 1 == remaining.len(),
                        _ => return false,
                    }
                }
                return false;
            }
            _ => {}
        }
    }
    false
}

fn encode_baseline_jpeg(width: u32, height: u32, pixels: &[u8]) -> Result<Vec<u8>> {
    let encoding_failed =
        || Error::new(E_FAIL, "Could not convert the boot logo to baseline JPEG.");
    // The caller holds COM initialization and validates the dimensions before decoding.
    unsafe {
        let stream = SHCreateMemStream(None).ok_or_else(encoding_failed)?;
        let encoder: IWICBitmapEncoder =
            CoCreateInstance(&CLSID_WICJpegEncoder, None, CLSCTX_INPROC_SERVER)?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        let mut options = None;
        encoder.CreateNewFrame(&mut frame, &mut options)?;
        let frame = frame.ok_or_else(encoding_failed)?;
        frame.Initialize(options.as_ref())?;
        frame.SetSize(width, height)?;
        let mut pixel_format = GUID_WICPixelFormat24bppBGR;
        frame.SetPixelFormat(&mut pixel_format)?;
        if pixel_format != GUID_WICPixelFormat24bppBGR {
            return Err(encoding_failed());
        }
        frame.WritePixels(height, width * 3, pixels)?;
        frame.Commit()?;
        encoder.Commit()?;

        let mut length = 0;
        stream.Seek(0, STREAM_SEEK_END, Some(&mut length))?;
        if length == 0 || length >= MAX_BYTES as u64 {
            return Err(encoding_failed());
        }
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let mut bytes = vec![0; length as usize];
        let mut read = 0;
        stream
            .Read(bytes.as_mut_ptr().cast(), length as u32, Some(&mut read))
            .ok()?;
        if u64::from(read) != length || !is_single_scan_baseline(&bytes) {
            return Err(encoding_failed());
        }
        Ok(bytes)
    }
}

fn validate_dimensions(width: u32, height: u32) -> Result<()> {
    if width == 0 || width > MAX_WIDTH || height == 0 || height > MAX_HEIGHT {
        Err(Error::new(
            E_INVALIDARG,
            format!("The boot logo must fit within {MAX_WIDTH} × {MAX_HEIGHT} pixels."),
        ))
    } else {
        Ok(())
    }
}

struct ComInitialization(bool);

impl ComInitialization {
    fn new() -> Result<Self> {
        let result = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if result == RPC_E_CHANGED_MODE {
            return Ok(Self(false));
        }
        result.ok()?;
        Ok(Self(true))
    }
}

impl Drop for ComInitialization {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE_PIXEL_GIF: &[u8] = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff\x2c\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02\x44\x01\x00\x3b";

    #[test]
    fn decodes_gif_and_checks_the_animation_canvas() {
        assert_eq!(
            validate_image(ONE_PIXEL_GIF).unwrap(),
            (BootLogoFormat::Gif, None)
        );

        let mut too_wide = ONE_PIXEL_GIF.to_vec();
        too_wide[6..8].copy_from_slice(&1025u16.to_le_bytes());
        assert!(validate_image(&too_wide).is_err());

        let mut outside_canvas = ONE_PIXEL_GIF.to_vec();
        outside_canvas[20] = 1;
        assert!(validate_image(&outside_canvas).is_err());
    }

    #[test]
    fn rejects_incomplete_and_unsupported_images() {
        assert!(validate_image(&ONE_PIXEL_GIF[..ONE_PIXEL_GIF.len() - 1]).is_err());
        assert!(validate_image(b"GIF89a\x01\x00\x01\x00\x3b").is_err());
        assert!(validate_image(b"\x89PNG\r\n\x1a\n").is_err());
        assert!(validate_image(&[0xff, 0xd8, 0xff, 0xd9]).is_err());
    }
}
