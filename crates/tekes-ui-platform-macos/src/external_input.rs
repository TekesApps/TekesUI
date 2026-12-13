//! Read only the representations actually offered to an eligible attachment target.
use crate::ExternalInput;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSBitmapImageFileType, NSBitmapImageRep, NSPasteboard, NSPasteboardItem, NSPasteboardType,
    NSPasteboardTypeFileURL, NSPasteboardTypePNG, NSPasteboardTypeTIFF,
};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSNumber, NSString, NSURL};
use std::ffi::c_void;
use std::path::PathBuf;

pub(crate) fn types() -> Retained<NSArray<NSPasteboardType>> {
    // SAFETY: AppKit exports these immutable type names for the process lifetime.
    unsafe {
        NSArray::from_slice(&[
            NSPasteboardTypeFileURL,
            NSPasteboardTypePNG,
            NSPasteboardTypeTIFF,
        ])
    }
}

pub(crate) fn read(board: &NSPasteboard) -> Vec<ExternalInput> {
    let Some(items) = board.pasteboardItems() else {
        return vec![];
    };
    items.iter().filter_map(|item| read_item(&item)).collect()
}

fn read_item(item: &NSPasteboardItem) -> Option<ExternalInput> {
    // Ask for exact representations in preference order. Conformance lookup
    // via availableTypeFromArray can miss data on an unbound NSPasteboardItem.
    // SAFETY: immutable AppKit type names, as in types().
    let (file, png, tiff) = unsafe {
        (
            NSPasteboardTypeFileURL,
            NSPasteboardTypePNG,
            NSPasteboardTypeTIFF,
        )
    };
    if let Some(value) = item.stringForType(file) {
        let path = NSURL::URLWithString(&value)
            .filter(|url| {
                url.isFileURL()
                    && url.host().is_none_or(|host| {
                        host.is_empty() || host.to_string().eq_ignore_ascii_case("localhost")
                    })
            })
            .and_then(|url| url.path())
            .map(|path| PathBuf::from(path.to_string()))
            .filter(|path| path.is_absolute());
        return Some(path.map(ExternalInput::File).unwrap_or_else(|| {
            ExternalInput::Rejected("The item is not a local file URL.".into())
        }));
    }
    let image = if let Some(data) = item.dataForType(png) {
        image_input(&data, true)
    } else if let Some(data) = item.dataForType(tiff) {
        image_input(&data, false)
    } else if item
        .types()
        .iter()
        .any(|kind| &*kind == png || &*kind == tiff)
    {
        Err("Missing image data.")
    } else {
        return None;
    };
    Some(image.unwrap_or_else(|reason| ExternalInput::Rejected(reason.into())))
}

// Use ImageIO metadata before decoding a compressed TIFF. NSBitmapImageRep
// alone may allocate the entire bitmap before exposing its dimensions.
#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithData(data: *const c_void, options: *const c_void) -> *const c_void;
    fn CGImageSourceCopyPropertiesAtIndex(
        source: *const c_void,
        index: usize,
        options: *const c_void,
    ) -> *mut c_void;
    static kCGImagePropertyPixelWidth: *const c_void;
    static kCGImagePropertyPixelHeight: *const c_void;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: *const c_void);
}

fn dimensions(data: &NSData) -> Option<(usize, usize)> {
    // SAFETY: NSData/CFData, CFDictionary/NSDictionary and CFString/NSString
    // are toll-free bridged. Balance the source's Create retain here and
    // transfer the properties' Copy retain to Retained. ImageIO returns numeric
    // pixel dimensions under the two constant string keys.
    unsafe {
        let source = CGImageSourceCreateWithData(std::ptr::from_ref(data).cast(), std::ptr::null());
        if source.is_null() {
            return None;
        }
        let properties = CGImageSourceCopyPropertiesAtIndex(source, 0, std::ptr::null());
        CFRelease(source);
        let properties =
            Retained::<NSDictionary<NSString, AnyObject>>::from_raw(properties.cast())?;
        let get = |key: *const c_void| {
            Some(
                properties
                    .objectForKey(&*key.cast::<NSString>())?
                    .downcast_ref::<NSNumber>()?
                    .unsignedIntegerValue(),
            )
        };
        Some((
            get(kCGImagePropertyPixelWidth)?,
            get(kCGImagePropertyPixelHeight)?,
        ))
    }
}

fn image_input(data: &NSData, png: bool) -> Result<ExternalInput, &'static str> {
    const PNG_LIMIT: usize = 8 * 1024 * 1024;
    const PIXELS: usize = 67_108_864;
    if png && data.length() > PNG_LIMIT {
        return Err("The PNG exceeds 8 MiB.");
    }
    if !png && data.length() > 4 * PIXELS {
        return Err("The source TIFF exceeds 256 MiB.");
    }
    let (width, height) = dimensions(data).ok_or("Unreadable image dimensions.")?;
    if !(1..=16_384).contains(&width) || !(1..=16_384).contains(&height) || width * height > PIXELS
    {
        return Err("Images must fit within 16,384 pixels per side and 67,108,864 pixels total.");
    }
    let bytes = if png {
        data.to_vec()
    } else {
        let bitmap = NSBitmapImageRep::imageRepWithData(data).ok_or("Unreadable TIFF image.")?;
        // SAFETY: an empty properties dictionary is valid for PNG encoding.
        let encoded = unsafe {
            bitmap.representationUsingType_properties(
                NSBitmapImageFileType::PNG,
                &NSDictionary::new(),
            )
        }
        .ok_or("Could not convert TIFF to PNG.")?;
        if encoded.length() > PNG_LIMIT {
            return Err("The converted PNG exceeds 8 MiB.");
        }
        encoded.to_vec()
    };
    Ok(ExternalInput::Image {
        media_type: "image/png".into(),
        bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 2,
        0, 0, 0, 144, 119, 83, 222, 0, 0, 0, 12, 73, 68, 65, 84, 120, 156, 99, 248, 207, 240, 31,
        0, 4, 0, 1, 255, 34, 10, 58, 240, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    #[test]
    fn pasteboard_file_wins_over_alternate_image_and_text() {
        let item = NSPasteboardItem::new();
        // SAFETY: immutable AppKit pasteboard constants.
        unsafe {
            assert!(item.setString_forType(
                &NSString::from_str("File A"),
                objc2_app_kit::NSPasteboardTypeString
            ));
            assert!(read_item(&item).is_none());
            assert!(item.setData_forType(&NSData::with_bytes(PNG), NSPasteboardTypePNG));
            assert_eq!(
                read_item(&item),
                Some(ExternalInput::Image {
                    media_type: "image/png".into(),
                    bytes: PNG.to_vec()
                })
            );
            assert!(item.setString_forType(
                &NSString::from_str("file:///tmp/File%20A"),
                NSPasteboardTypeFileURL
            ));
        }
        assert_eq!(
            read_item(&item),
            Some(ExternalInput::File("/tmp/File A".into()))
        );
    }

    #[test]
    fn pasteboard_tiff_is_converted_to_png_and_invalid_input_is_reported() {
        let bitmap = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(PNG)).unwrap();
        let tiff = bitmap.TIFFRepresentation().unwrap();
        let item = NSPasteboardItem::new();
        // SAFETY: immutable AppKit pasteboard constant.
        let format = unsafe { NSPasteboardTypeTIFF };
        assert!(item.setData_forType(&tiff, format));
        let result = read_item(&item);
        let Some(ExternalInput::Image { media_type, bytes }) = result else {
            panic!("expected converted TIFF, got {result:?}")
        };
        assert_eq!(media_type, "image/png");
        assert!(bytes.starts_with(&PNG[..8]));
        assert_eq!(dimensions(&NSData::with_bytes(&bytes)), Some((1, 1)));
        assert!(item.setData_forType(&NSData::with_bytes(b"not an image"), format));
        assert!(matches!(read_item(&item), Some(ExternalInput::Rejected(_))));
    }
}
