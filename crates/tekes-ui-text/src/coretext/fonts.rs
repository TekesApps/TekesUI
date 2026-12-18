//! 字体创建与字体身份登记。
//!
//! CoreText 的字体（含排版时自动回退出来的字体）通过 [`CoreTextFonts`] 映射成
//! [`FontKey`]。身份键参照参照实现的做法：PostScript 名、字号、符号特征、字体矩阵、
//! 变体轴取值；同一身份得到同一个 `FontKey`，登记顺序决定编号，所以同一进程里同一
//! 登记表的结果是确定的。
//!
//! 登记表不是 `Send`（CTFont 在 objc2 里没有标 `Send`/`Sync`），排版器和光栅化器要
//! 在同一线程上共享同一个 [`CoreTextFonts`]（克隆是共享，不是复制）。

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr;
use std::rc::Rc;

use objc2_core_foundation::{CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_text::{
    CTFont, CTFontDescriptor, CTFontSymbolicTraits, CTFontUIFontType,
    kCTFontFeatureSelectorIdentifierKey, kCTFontFeatureSettingsAttribute,
    kCTFontFeatureTypeIdentifierKey, kCTFontOpticalSizeAttribute, kCTFontSymbolicTrait,
    kCTFontTraitsAttribute, kCTFontWeightTrait,
};

use crate::model::FontInfo;
use crate::style::{FontFamily, TextStyle};
use tekes_ui_scene::FontKey;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Identity {
    post_script_name: String,
    size_bits: u64,
    traits: u32,
    matrix: [u64; 6],
    /// (轴标识, 取值的 f64 位模式)，按轴标识排序。
    variation: Vec<(i64, u64)>,
    /// (feature type id, feature selector id), sorted.
    feature_settings: Vec<(i64, i64)>,
}

const MAX_CACHED_FONTS: usize = 512;

struct Entry {
    identity: Identity,
    font: CFRetained<CTFont>,
    info: FontInfo,
    last_used: u64,
}

#[derive(Default)]
struct Inner {
    by_identity: HashMap<Identity, FontKey>,
    by_key: HashMap<FontKey, usize>,
    entries: Vec<Entry>,
    next_key: u32,
    clock: u64,
}

/// CoreText 字体登记表。克隆得到同一张表的另一个句柄。
#[derive(Clone, Default)]
pub struct CoreTextFonts {
    inner: Rc<RefCell<Inner>>,
}

impl std::fmt::Debug for CoreTextFonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreTextFonts")
            .field("fonts", &self.inner.borrow().entries.len())
            .finish()
    }
}

/// CSS 风格的 100..=900 字重映射到 CoreText 的 `kCTFontWeightTrait`（-1..1）。
/// 数值是 AppKit 的 `NSFontWeight*` 常量。
fn weight_trait(weight: u16) -> f64 {
    match weight {
        0..=100 => -0.8,
        101..=200 => -0.6,
        201..=300 => -0.4,
        301..=400 => 0.0,
        401..=500 => 0.23,
        501..=600 => 0.3,
        601..=700 => 0.4,
        701..=800 => 0.56,
        _ => 0.62,
    }
}

/// AAT `kNumberSpacingType` feature type identifier.
const NUMBER_SPACING_TYPE: i64 = 6;
/// AAT `kMonospacedNumbersSelector` feature selector identifier (`tnum`).
const MONOSPACED_NUMBERS_SELECTOR: i64 = 0;

impl CoreTextFonts {
    pub fn new() -> CoreTextFonts {
        CoreTextFonts::default()
    }

    /// 按样式创建 CTFont（不登记）。
    ///
    /// 系统界面字体用 `CTFontCreateUIFontForLanguage(kCTFontUIFontSystem, size, nil)`，
    /// 失败时退回 `.AppleSystemUIFont`。字重不是 400 时，用字重特征生成变体。
    pub fn create_font(&self, style: &TextStyle) -> CFRetained<CTFont> {
        self.create_font_with_features(style, false, false)
    }

    /// Create a `CTFont` for `style` with OpenType/AAT tabular (monospaced) digits enabled.
    pub fn create_tabular_font(&self, style: &TextStyle) -> CFRetained<CTFont> {
        self.create_font_with_features(style, true, false)
    }

    /// Create a `CTFont` for `style` with CoreText automatic optical sizing (`"auto"`) enabled.
    pub fn create_optical_font(&self, style: &TextStyle) -> CFRetained<CTFont> {
        self.create_font_with_features(style, false, true)
    }

    fn create_font_with_features(
        &self,
        style: &TextStyle,
        tabular_numbers: bool,
        optical_sizing: bool,
    ) -> CFRetained<CTFont> {
        let size = f64::from(style.size);
        let base = match &style.family {
            FontFamily::SystemUi => {
                // SAFETY: 参数都是有效值，language 传 None。
                unsafe { CTFont::new_ui_font_for_language(CTFontUIFontType::System, size, None) }
                    .unwrap_or_else(|| {
                        let name = CFString::from_str(".AppleSystemUIFont");
                        // SAFETY: matrix 传空指针表示单位矩阵。
                        unsafe { CTFont::with_name(&name, size, ptr::null()) }
                    })
            }
            FontFamily::Named(name) => {
                let name = CFString::from_str(name);
                // SAFETY: 同上。
                unsafe { CTFont::with_name(&name, size, ptr::null()) }
            }
        };
        if style.weight == 400 && !style.italic && !tabular_numbers && !optical_sizing {
            return base;
        }
        let weight_num =
            (style.weight != 400).then(|| CFNumber::new_f64(weight_trait(style.weight)));
        let italic_num = style
            .italic
            .then(|| CFNumber::new_i64(i64::from(CTFontSymbolicTraits::TraitItalic.0)));
        let weight_traits = if weight_num.is_some() || italic_num.is_some() {
            let mut t_keys: Vec<&CFString> = Vec::with_capacity(2);
            let mut t_vals: Vec<&CFType> = Vec::with_capacity(2);
            if let Some(w) = &weight_num {
                t_keys.push(unsafe { kCTFontWeightTrait });
                t_vals.push(w.as_ref());
            }
            if let Some(it) = &italic_num {
                t_keys.push(unsafe { kCTFontSymbolicTrait });
                t_vals.push(it.as_ref());
            }
            Some(CFDictionary::<CFString, CFType>::from_slices(
                &t_keys, &t_vals,
            ))
        } else {
            None
        };
        let feature_settings = tabular_numbers.then(|| {
            let feature_type = CFNumber::new_i64(NUMBER_SPACING_TYPE);
            let feature_selector = CFNumber::new_i64(MONOSPACED_NUMBERS_SELECTOR);
            let feature_dict = CFDictionary::<CFString, CFType>::from_slices(
                &[unsafe { kCTFontFeatureTypeIdentifierKey }, unsafe {
                    kCTFontFeatureSelectorIdentifierKey
                }],
                &[feature_type.as_ref(), feature_selector.as_ref()],
            );
            CFArray::<CFDictionary>::from_objects(&[feature_dict.as_ref()])
        });
        let optical_size = optical_sizing.then(|| CFString::from_str("auto"));
        let mut attr_keys: Vec<&CFString> = Vec::with_capacity(3);
        let mut attr_vals: Vec<&CFType> = Vec::with_capacity(3);
        if let Some(traits) = &weight_traits {
            attr_keys.push(unsafe { kCTFontTraitsAttribute });
            attr_vals.push(traits.as_ref());
        }
        if let Some(features) = &feature_settings {
            attr_keys.push(unsafe { kCTFontFeatureSettingsAttribute });
            attr_vals.push(features.as_ref());
        }
        if let Some(optical) = &optical_size {
            attr_keys.push(unsafe { kCTFontOpticalSizeAttribute });
            attr_vals.push(optical.as_ref());
        }
        let attrs = CFDictionary::<CFString, CFType>::from_slices(&attr_keys, &attr_vals);
        // SAFETY: attrs 是 CFString 到 CFType 的字典，符合描述符属性的要求。
        let descriptor = unsafe { CTFontDescriptor::with_attributes(attrs.as_opaque()) };
        // SAFETY: matrix 为空指针，size 保持原值，descriptor 有效。
        let derived = unsafe { base.copy_with_attributes(0.0, ptr::null(), Some(&descriptor)) };
        if style.italic {
            let has_italic =
                unsafe { derived.symbolic_traits() }.contains(CTFontSymbolicTraits::TraitItalic);
            if !has_italic
                && let Some(with_italic) = unsafe {
                    derived.copy_with_symbolic_traits(
                        0.0,
                        ptr::null(),
                        CTFontSymbolicTraits::TraitItalic,
                        CTFontSymbolicTraits::TraitItalic,
                    )
                }
            {
                return with_italic;
            }
        }
        derived
    }

    /// 登记一个字体并返回它的 `FontKey`；已登记的身份返回原来的键。
    pub fn key_for(&self, font: &CTFont) -> FontKey {
        // Registered fonts are retained by this registry: pointer identity is
        // safe for the common repeated CTRun font, without rebuilding variation
        // dictionaries and PostScript strings for every wrapped line.
        {
            let mut inner = self.inner.borrow_mut();
            let next_tick = inner.clock.wrapping_add(1);
            inner.clock = next_tick;
            if let Some(entry) = inner
                .entries
                .iter_mut()
                .find(|entry| ptr::eq(entry.font.as_ref(), font))
            {
                entry.last_used = next_tick;
                return entry.info.key;
            }
        }
        let identity = identity_of(font);
        let mut inner = self.inner.borrow_mut();
        let now = inner.clock;
        if let Some(&key) = inner.by_identity.get(&identity) {
            if let Some(&idx) = inner.by_key.get(&key) {
                inner.entries[idx].last_used = now;
            }
            return key;
        }
        let key = FontKey(inner.next_key);
        inner.next_key = inner
            .next_key
            .checked_add(1)
            .expect("CoreTextFonts key space exhausted");
        if inner.entries.len() >= MAX_CACHED_FONTS
            && let Some(victim_idx) = inner
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(idx, _)| idx)
        {
            let removed = inner.entries.swap_remove(victim_idx);
            inner.by_identity.remove(&removed.identity);
            inner.by_key.remove(&removed.info.key);
            if let Some(swapped) = inner.entries.get(victim_idx) {
                let swapped_key = swapped.info.key;
                inner.by_key.insert(swapped_key, victim_idx);
            }
        }
        // SAFETY: font 是有效的 CTFont；这里只读属性。
        let (size, traits) = unsafe { (font.size(), font.symbolic_traits()) };
        let info = FontInfo {
            key,
            post_script_name: identity.post_script_name.clone(),
            size,
            is_color: traits.contains(CTFontSymbolicTraits::TraitColorGlyphs),
        };
        // 保留一份字体的强引用，光栅化时按键取回。
        let retained = retain_font(font);
        let idx = inner.entries.len();
        inner.entries.push(Entry {
            identity: identity.clone(),
            font: retained,
            info,
            last_used: now,
        });
        inner.by_identity.insert(identity, key);
        inner.by_key.insert(key, idx);
        key
    }

    pub fn info(&self, key: FontKey) -> Option<FontInfo> {
        let inner = self.inner.borrow();
        inner
            .by_key
            .get(&key)
            .and_then(|&idx| inner.entries.get(idx))
            .map(|e| e.info.clone())
    }

    pub fn font(&self, key: FontKey) -> Option<CFRetained<CTFont>> {
        let inner = self.inner.borrow();
        inner
            .by_key
            .get(&key)
            .and_then(|&idx| inner.entries.get(idx))
            .map(|e| e.font.clone())
    }

    /// 已登记的字体数。
    pub fn len(&self) -> usize {
        self.inner.borrow().entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

fn retain_font(font: &CTFont) -> CFRetained<CTFont> {
    // SAFETY: font 是有效引用；CFRetained::retain 对它加一次引用计数。
    unsafe { CFRetained::retain(ptr::NonNull::from(font)) }
}

fn identity_of(font: &CTFont) -> Identity {
    // SAFETY: 全是只读属性查询。
    unsafe {
        let post_script_name = font.post_script_name().to_string();
        let size_bits = font.size().to_bits();
        let traits = font.symbolic_traits().0;
        let m = font.matrix();
        let matrix = [m.a, m.b, m.c, m.d, m.tx, m.ty].map(f64::to_bits);
        let mut variation = Vec::new();
        if let Some(dict) = font.variation() {
            let count = dict.count();
            if count > 0 {
                let n = count as usize;
                let mut keys: Vec<*const c_void> = vec![ptr::null(); n];
                let mut values: Vec<*const c_void> = vec![ptr::null(); n];
                dict.keys_and_values(keys.as_mut_ptr(), values.as_mut_ptr());
                for (k, v) in keys.into_iter().zip(values) {
                    if k.is_null() || v.is_null() {
                        continue;
                    }
                    // Verify CoreFoundation dynamic type before downcasting to `CFNumber`.
                    let k_cf = &*(k as *const CFType);
                    let v_cf = &*(v as *const CFType);
                    if let (Some(k), Some(v)) = (
                        k_cf.downcast_ref::<CFNumber>(),
                        v_cf.downcast_ref::<CFNumber>(),
                    ) && let (Some(k), Some(v)) = (k.as_i64(), v.as_f64())
                    {
                        variation.push((k, v.to_bits()));
                    }
                }
                variation.sort_unstable();
            }
        }
        let mut feature_settings = Vec::new();
        if let Some(array) = font.feature_settings() {
            let count = array.count();
            for index in 0..count {
                let ptr = array.value_at_index(index);
                if ptr.is_null() {
                    continue;
                }
                let item = &*(ptr as *const CFType);
                if let Some(dict) = item.downcast_ref::<CFDictionary>() {
                    let type_ptr = dict
                        .value(kCTFontFeatureTypeIdentifierKey as *const CFString as *const c_void);
                    let sel_ptr = dict.value(
                        kCTFontFeatureSelectorIdentifierKey as *const CFString as *const c_void,
                    );
                    if !type_ptr.is_null() && !sel_ptr.is_null() {
                        let type_cf = &*(type_ptr as *const CFType);
                        let sel_cf = &*(sel_ptr as *const CFType);
                        if let (Some(t), Some(s)) = (
                            type_cf.downcast_ref::<CFNumber>(),
                            sel_cf.downcast_ref::<CFNumber>(),
                        ) && let (Some(t), Some(s)) = (t.as_i64(), s.as_i64())
                        {
                            feature_settings.push((t, s));
                        }
                    }
                }
            }
            feature_settings.sort_unstable();
        }
        Identity {
            post_script_name,
            size_bits,
            traits,
            matrix,
            variation,
            feature_settings,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_handles_empty_and_weighted_variation_dicts_without_ub() {
        let fonts = CoreTextFonts::new();
        let regular = fonts.create_font(&TextStyle::system(13.0));
        let bold = fonts.create_font(&TextStyle::system(13.0).with_weight(700));
        let reg_key = fonts.key_for(&regular);
        let bold_key = fonts.key_for(&bold);
        assert_eq!(reg_key, fonts.key_for(&regular));
        assert_eq!(bold_key, fonts.key_for(&bold));
        let _ = identity_of(&regular);
        let _ = identity_of(&bold);
    }

    #[test]
    fn tabular_font_distinct_identity_and_monospaced_digits() {
        use crate::{ShapeOptions, Shaper, coretext::CoreTextShaper};
        let fonts = CoreTextFonts::new();
        let style = TextStyle::system(14.0);
        let default_font = fonts.create_font(&style);
        let tnum_font = fonts.create_tabular_font(&style);
        assert_ne!(
            fonts.key_for(&default_font),
            fonts.key_for(&tnum_font),
            "tabular font must not alias default proportional font key"
        );
        let mut shaper = CoreTextShaper::new(fonts);
        let ones = shaper.shape_tabular("1111", &style, &ShapeOptions::default());
        let eights = shaper.shape_tabular("8888", &style, &ShapeOptions::default());
        assert_eq!(
            ones.lines[0].width_trimmed, eights.lines[0].width_trimmed,
            "tabular digits 1111 and 8888 must have identical trimmed width"
        );
    }

    #[test]
    fn evicts_lru_font_and_keeps_keys_strictly_monotonic() {
        let fonts = CoreTextFonts::new();
        let mut first_key = None;
        let mut prev_raw = None;
        for i in 0..700 {
            let font = fonts.create_font(&TextStyle::system(10.0 + i as f32 * 0.25));
            let key = fonts.key_for(&font);
            if let Some(prev) = prev_raw {
                assert!(key.0 > prev, "font keys must remain strictly monotonic");
            }
            prev_raw = Some(key.0);
            if i == 0 {
                first_key = Some(key);
            }
        }
        assert_eq!(fonts.len(), MAX_CACHED_FONTS);
        assert!(
            fonts.info(first_key.unwrap()).is_none(),
            "oldest font should have been evicted"
        );
        // Re-registering evicted font assigns a new strictly higher key without aliasing.
        let recycled_font = fonts.create_font(&TextStyle::system(10.0));
        let new_key = fonts.key_for(&recycled_font);
        assert!(new_key.0 > prev_raw.unwrap());
        assert_eq!(fonts.len(), MAX_CACHED_FONTS);
    }

    #[test]
    fn optical_font_creates_and_registers_cleanly_at_small_and_display_sizes() {
        let fonts = CoreTextFonts::new();
        let small = fonts.create_optical_font(&TextStyle::system(11.0));
        let display = fonts.create_optical_font(&TextStyle::system(36.0));
        let small_key = fonts.key_for(&small);
        let display_key = fonts.key_for(&display);
        assert_ne!(small_key, display_key);
        assert_eq!(small_key, fonts.key_for(&small));
        assert_eq!(display_key, fonts.key_for(&display));
        let small_info = fonts
            .info(small_key)
            .expect("small optical font registered");
        let display_info = fonts
            .info(display_key)
            .expect("display optical font registered");
        assert_eq!(small_info.size, 11.0);
        assert_eq!(display_info.size, 36.0);
    }

    #[test]
    fn italic_and_bold_italic_produce_distinct_keys_with_italic_trait() {
        let fonts = CoreTextFonts::new();
        let regular = fonts.create_font(&TextStyle::system(14.0));
        let bold = fonts.create_font(&TextStyle::system(14.0).with_weight(700));
        let italic = fonts.create_font(&TextStyle::system(14.0).with_italic(true));
        let bold_italic =
            fonts.create_font(&TextStyle::system(14.0).with_weight(700).with_italic(true));
        let reg_k = fonts.key_for(&regular);
        let bold_k = fonts.key_for(&bold);
        let italic_k = fonts.key_for(&italic);
        let bi_k = fonts.key_for(&bold_italic);
        assert_ne!(reg_k, italic_k);
        assert_ne!(bold_k, italic_k);
        assert_ne!(bold_k, bi_k);
        assert_ne!(italic_k, bi_k);
        assert!(unsafe { italic.symbolic_traits() }.contains(CTFontSymbolicTraits::TraitItalic));
        assert!(
            unsafe { bold_italic.symbolic_traits() }.contains(CTFontSymbolicTraits::TraitItalic)
        );
    }
}
