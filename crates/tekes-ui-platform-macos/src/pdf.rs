//! Native macOS PDF inspection and page rasterization backed by PDFKit + CoreGraphics.

/// Summary of an opened PDF document.
#[derive(Clone, Debug, PartialEq)]
pub struct PdfDocumentSummary {
    pub page_count: usize,
    pub is_locked: bool,
    pub page_texts: Vec<String>,
    pub page_sizes: Vec<(f32, f32)>,
}

/// Premultiplied RGBA8 rasterization of a single PDF page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfRenderedPage {
    pub page_index: usize,
    pub width: u32,
    pub height: u32,
    pub rgba8_premul: Vec<u8>,
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{PdfDocumentSummary, PdfRenderedPage};
    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::{msg_send, sel};
    use objc2_core_foundation::CGRect;
    use objc2_core_graphics::{
        CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, CGImageByteOrderInfo,
    };
    use objc2_foundation::{NSData, NSString};
    use std::ffi::c_void;

    #[link(name = "PDFKit", kind = "framework")]
    unsafe extern "C" {}

    const PDF_DISPLAY_BOX_MEDIA: isize = 0;
    const PDF_DISPLAY_BOX_CROP: isize = 1;
    const MAX_RENDER_SIDE_PX: f32 = 2200.0;

    fn open_pdf_document(
        bytes: &[u8],
        password: Option<&str>,
    ) -> Result<Retained<AnyObject>, String> {
        let cls = AnyClass::get(c"PDFDocument")
            .ok_or_else(|| "PDFKit PDFDocument class is unavailable".to_owned())?;
        let data = NSData::with_bytes(bytes);
        // SAFETY: `cls` is Objective-C `PDFDocument`; `alloc` returns a +1 uninitialized instance and
        // `initWithData:` transfers ownership of a +1 initialized instance (or nil).
        let doc: Option<Retained<AnyObject>> = unsafe {
            let obj: *mut AnyObject = msg_send![cls, alloc];
            if obj.is_null() {
                None
            } else {
                let initialized: *mut AnyObject = msg_send![obj, initWithData: &*data];
                Retained::from_raw(initialized)
            }
        };
        let doc = doc.ok_or_else(|| "Invalid or unreadable PDF document".to_owned())?;
        // SAFETY: `isLocked` and `pageCount` are standard PDFDocument selectors.
        let locked: bool = unsafe { msg_send![&*doc, isLocked] };
        let count: usize = unsafe { msg_send![&*doc, pageCount] };
        if !locked && count == 0 {
            return Err("PDF document has no pages".to_owned());
        }
        if locked && let Some(pw) = password {
            let pw_ns = NSString::from_str(pw);
            // SAFETY: `unlockWithPassword:` takes an `NSString *` and returns `BOOL`.
            let _: bool = unsafe { msg_send![&*doc, unlockWithPassword: &*pw_ns] };
        }
        Ok(doc)
    }

    fn page_crop_box(page: &AnyObject) -> CGRect {
        // SAFETY: `boundsForBox:` is a standard PDFPage selector taking `PDFDisplayBox` (`isize`).
        let crop: CGRect = unsafe { msg_send![page, boundsForBox: PDF_DISPLAY_BOX_CROP] };
        if crop.size.width > 0.5 && crop.size.height > 0.5 {
            crop
        } else {
            // SAFETY: fallback to MediaBox when CropBox is degenerate.
            unsafe { msg_send![page, boundsForBox: PDF_DISPLAY_BOX_MEDIA] }
        }
    }

    pub fn inspect_pdf_bytes(
        bytes: &[u8],
        password: Option<&str>,
    ) -> Result<PdfDocumentSummary, String> {
        autoreleasepool(|_| {
            let doc = open_pdf_document(bytes, password)?;
            // SAFETY: `isLocked` and `pageCount` are valid PDFDocument selectors.
            let is_locked: bool = unsafe { msg_send![&*doc, isLocked] };
            let page_count: usize = unsafe { msg_send![&*doc, pageCount] };
            if is_locked {
                return Ok(PdfDocumentSummary {
                    page_count,
                    is_locked: true,
                    page_texts: Vec::new(),
                    page_sizes: Vec::new(),
                });
            }
            if page_count == 0 {
                return Err("PDF document has no pages".to_owned());
            }

            let mut page_texts = Vec::with_capacity(page_count);
            let mut page_sizes = Vec::with_capacity(page_count);
            for idx in 0..page_count {
                // SAFETY: `idx < page_count`, so `pageAtIndex:` returns a valid retained/autoreleased PDFPage.
                let page: Option<Retained<AnyObject>> =
                    unsafe { msg_send![&*doc, pageAtIndex: idx] };
                let Some(page) = page else {
                    page_texts.push(String::new());
                    page_sizes.push((612.0, 792.0));
                    continue;
                };
                let bounds = page_crop_box(&page);
                let w = (bounds.size.width as f32).max(1.0);
                let h = (bounds.size.height as f32).max(1.0);
                page_sizes.push((w, h));
                // SAFETY: `[PDFPage string]` returns an optional `NSString *`.
                let text_ns: Option<Retained<NSString>> = unsafe { msg_send![&*page, string] };
                page_texts.push(text_ns.map(|s| s.to_string()).unwrap_or_default());
            }

            Ok(PdfDocumentSummary {
                page_count,
                is_locked: false,
                page_texts,
                page_sizes,
            })
        })
    }

    pub fn render_pdf_page_bytes(
        bytes: &[u8],
        password: Option<&str>,
        page_index: usize,
        scale: f32,
    ) -> Result<PdfRenderedPage, String> {
        autoreleasepool(|_| {
            let doc = open_pdf_document(bytes, password)?;
            // SAFETY: `isLocked` and `pageCount` are standard PDFDocument selectors.
            let is_locked: bool = unsafe { msg_send![&*doc, isLocked] };
            if is_locked {
                return Err("PDF is password-protected".to_owned());
            }
            let page_count: usize = unsafe { msg_send![&*doc, pageCount] };
            if page_index >= page_count {
                return Err(format!(
                    "PDF page {} is out of range ({} pages)",
                    page_index + 1,
                    page_count
                ));
            }
            // SAFETY: `page_index < page_count`.
            let page: Option<Retained<AnyObject>> =
                unsafe { msg_send![&*doc, pageAtIndex: page_index] };
            let page = page.ok_or_else(|| format!("Failed to load PDF page {}", page_index + 1))?;
            let bounds = page_crop_box(&page);
            let page_w = (bounds.size.width as f32).max(1.0);
            let page_h = (bounds.size.height as f32).max(1.0);

            let mut eff_scale = if scale.is_finite() {
                scale.clamp(0.25, 4.0)
            } else {
                1.0
            };
            let max_dim = (page_w * eff_scale).max(page_h * eff_scale);
            if max_dim > MAX_RENDER_SIDE_PX {
                eff_scale *= MAX_RENDER_SIDE_PX / max_dim;
            }
            let px_w = ((page_w * eff_scale).round() as usize).clamp(1, 2200);
            let px_h = ((page_h * eff_scale).round() as usize).clamp(1, 2200);
            let stride = px_w * 4;
            let mut rgba8_premul = vec![255u8; stride * px_h];

            let space = CGColorSpace::new_device_rgb()
                .ok_or_else(|| "Unable to create RGB color space for PDF render".to_owned())?;
            let bitmap_info =
                CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order32Big.0;
            // SAFETY: `rgba8_premul` has size `px_w * px_h * 4` and outlives `ctx`.
            let ctx = unsafe {
                CGBitmapContextCreate(
                    rgba8_premul.as_mut_ptr().cast::<c_void>(),
                    px_w,
                    px_h,
                    8,
                    stride,
                    Some(&space),
                    bitmap_info,
                )
            }
            .ok_or_else(|| "CGBitmapContextCreate failed for PDF render".to_owned())?;

            // Fill opaque white paper surface cleanly before drawing the PDF page.
            CGContext::set_rgb_fill_color(Some(&ctx), 1.0, 1.0, 1.0, 1.0);
            CGContext::fill_rect(
                Some(&ctx),
                CGRect::new(
                    objc2_core_foundation::CGPoint::new(0.0, 0.0),
                    objc2_core_foundation::CGSize::new(px_w as f64, px_h as f64),
                ),
            );

            let sx = px_w as f64 / bounds.size.width.max(1.0);
            let sy = px_h as f64 / bounds.size.height.max(1.0);
            CGContext::scale_ctm(Some(&ctx), sx, sy);
            CGContext::translate_ctm(Some(&ctx), -bounds.origin.x, -bounds.origin.y);

            let has_draw_box: bool =
                unsafe { msg_send![&*page, respondsToSelector: sel!(drawWithBox:toContext:)] };
            let ctx_ptr: *const CGContext = &*ctx;
            if has_draw_box {
                // SAFETY: `PDFPage drawWithBox:toContext:` takes `PDFDisplayBox` (`isize`) and a valid `CGContextRef`.
                unsafe {
                    let _: () =
                        msg_send![&*page, drawWithBox: PDF_DISPLAY_BOX_CROP, toContext: ctx_ptr];
                }
            } else {
                return Err("PDFPage drawWithBox:toContext: selector unavailable".to_owned());
            }
            drop(ctx);

            Ok(PdfRenderedPage {
                page_index,
                width: px_w as u32,
                height: px_h as u32,
                rgba8_premul,
            })
        })
    }
}

#[cfg(not(target_os = "macos"))]
mod macos {
    use super::{PdfDocumentSummary, PdfRenderedPage};

    pub fn inspect_pdf_bytes(
        _bytes: &[u8],
        _password: Option<&str>,
    ) -> Result<PdfDocumentSummary, String> {
        Err("PDF preview is only supported on macOS".to_owned())
    }

    pub fn render_pdf_page_bytes(
        _bytes: &[u8],
        _password: Option<&str>,
        _page_index: usize,
        _scale: f32,
    ) -> Result<PdfRenderedPage, String> {
        Err("PDF preview is only supported on macOS".to_owned())
    }
}

pub use macos::{inspect_pdf_bytes, render_pdf_page_bytes};

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    fn build_two_page_test_pdf() -> Vec<u8> {
        let content_p1 =
            "0 0 0 rg 40 500 200 180 re f BT /F1 18 Tf 50 700 Td (PageOneAlphaNeedle) Tj ET\n";
        let content_p2 = "BT /F1 18 Tf 50 700 Td (PageTwoBetaNeedle) Tj ET\n";
        let objs = vec![
            "1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n".to_owned(),
            "2 0 obj\n<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>\nendobj\n".to_owned(),
            "3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 800] /Resources << /Font << /F1 5 0 R >> >> /Contents 6 0 R >>\nendobj\n".to_owned(),
            "4 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 800] /Resources << /Font << /F1 5 0 R >> >> /Contents 7 0 R >>\nendobj\n".to_owned(),
            "5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n".to_owned(),
            format!("6 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\n", content_p1.len(), content_p1),
            format!("7 0 obj\n<< /Length {} >>\nstream\n{}endstream\nendobj\n", content_p2.len(), content_p2),
        ];

        let mut pdf = String::from("%PDF-1.4\n");
        let mut offsets = vec![0usize];
        for obj in &objs {
            offsets.push(pdf.len());
            pdf.push_str(obj);
        }
        let xref_offset = pdf.len();
        pdf.push_str(&format!("xref\n0 {}\n", objs.len() + 1));
        pdf.push_str("0000000000 65535 f \n");
        for off in offsets.iter().skip(1) {
            pdf.push_str(&format!("{off:010} 00000 n \n"));
        }
        pdf.push_str(&format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            objs.len() + 1,
            xref_offset
        ));
        pdf.into_bytes()
    }

    #[test]
    fn inspects_and_renders_multipage_pdf_upright() {
        let bytes = build_two_page_test_pdf();
        let summary = inspect_pdf_bytes(&bytes, None).expect("valid 2-page PDF");
        assert!(!summary.is_locked);
        assert_eq!(summary.page_count, 2);
        assert_eq!(summary.page_sizes.len(), 2);
        assert!(
            summary.page_texts[0].contains("PageOneAlphaNeedle"),
            "got {:?}",
            summary.page_texts[0]
        );
        assert!(
            summary.page_texts[1].contains("PageTwoBetaNeedle"),
            "got {:?}",
            summary.page_texts[1]
        );

        let p1 = render_pdf_page_bytes(&bytes, None, 0, 1.0).expect("render page 1");
        assert_eq!(p1.page_index, 0);
        assert_eq!(p1.width, 300);
        assert_eq!(p1.height, 800);
        assert_eq!(p1.rgba8_premul.len(), 300 * 800 * 4);

        // Dark rectangle is at PDF y=500..680 out of 800 (top half of page -> y < height/2 in buffer).
        let mut dark_top = 0usize;
        let mut dark_bottom = 0usize;
        let half = (p1.height / 2) as usize;
        for y in 0..p1.height as usize {
            for x in 0..p1.width as usize {
                let off = (y * p1.width as usize + x) * 4;
                if p1.rgba8_premul[off] < 60
                    && p1.rgba8_premul[off + 1] < 60
                    && p1.rgba8_premul[off + 2] < 60
                {
                    if y < half {
                        dark_top += 1;
                    } else {
                        dark_bottom += 1;
                    }
                }
            }
        }
        assert!(
            dark_top > 5000 && dark_bottom == 0,
            "expected upright PDF orientation (dark_top={dark_top}, dark_bottom={dark_bottom})"
        );
    }

    #[test]
    fn rejects_corrupt_pdf_bytes() {
        assert!(inspect_pdf_bytes(b"not a pdf", None).is_err());
    }
}
