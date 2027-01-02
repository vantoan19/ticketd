use super::{ChatLocalFilePreview, local_unreadable};

/// Decode a HEIC photo through an installed platform decoder, from bounded bytes.
pub fn preview_heic(bytes: &[u8]) -> ChatLocalFilePreview {
    if bytes.len() as u64 > super::LOCAL_IMAGE_BYTES {
        return local_unreadable("This HEIC photo is too large to preview.");
    }
    #[cfg(windows)]
    if let Ok(src) = windows_image(bytes) {
        return ChatLocalFilePreview::Image { src };
    }
    #[cfg(not(windows))]
    let _ = bytes;
    #[cfg(windows)]
    const REASON: &str = "This HEIC photo needs the Windows HEIF and HEVC extensions, or it could not be decoded within the preview limits.";
    #[cfg(not(windows))]
    const REASON: &str = "HEIC photo preview is unavailable on this system.";
    local_unreadable(REASON)
}

#[cfg(windows)]
fn windows_image(bytes: &[u8]) -> Result<String, ()> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use windows::{
        Graphics::Imaging::{
            BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform,
            ColorManagementMode, ExifOrientationMode,
        },
        Storage::Streams::{DataWriter, InMemoryRandomAccessStream},
    };

    // Feed the installed decoder only the verified bytes. The decoder gets no file path.
    let decode = || -> windows::core::Result<_> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(bytes)?;
        writer.StoreAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        BitmapDecoder::CreateWithIdAsync(BitmapDecoder::HeifDecoderId()?, &stream)?.join()
    };
    let decoder = decode().map_err(|_| ())?;
    let width = decoder.OrientedPixelWidth().map_err(|_| ())?;
    let height = decoder.OrientedPixelHeight().map_err(|_| ())?;
    let pixels = width
        .checked_mul(height)
        .filter(|&pixels| pixels <= 16_000_000)
        .ok_or(())?;
    if width == 0 || height == 0 || width > 16_384 || height > 16_384 {
        return Err(());
    }
    let pixel_data = || -> windows::core::Result<_> {
        decoder
            .GetPixelDataTransformedAsync(
                BitmapPixelFormat::Rgba8,
                BitmapAlphaMode::Straight,
                &BitmapTransform::new()?,
                ExifOrientationMode::RespectExifOrientation,
                ColorManagementMode::ColorManageToSRgb,
            )?
            .join()?
            .DetachPixelData()
    };
    let rgba = pixel_data().map_err(|_| ())?;
    if rgba.len() != (pixels * 4) as usize {
        return Err(());
    }
    let mut png = Vec::new();
    let mut encoder = png::Encoder::new(&mut png, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder
        .write_header()
        .map_err(|_| ())?
        .write_image_data(&rgba)
        .map_err(|_| ())?;
    if png.len() as u64 > super::LOCAL_IMAGE_BYTES {
        return Err(());
    }
    Ok(format!("data:image/png;base64,{}", STANDARD.encode(png)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_undecodable_heic_photo_explains_the_preview_failure() {
        let super::ChatLocalFilePreview::Unreadable { reason } =
            super::preview_heic(b"not a photo")
        else {
            panic!("an unrecognized photo needs an explanation");
        };
        assert!(reason.contains("HEIC"));
    }
}
