use tekes_ui_text::{
    LabelLayout, LineOpticalOverhang, Paragraph, TypographyOptions, leading_hanging_punctuation,
    suppress_widow, trailing_hanging_punctuation,
};

#[test]
fn typography_options_defaults_and_builders() {
    let opts = TypographyOptions::default();
    assert!(!opts.widow_suppression);
    assert!(!opts.hanging_punctuation);
    assert!(!opts.optical_sizing);

    let configured = opts
        .with_widow_suppression(true)
        .with_hanging_punctuation(true)
        .with_optical_sizing(true);
    assert!(configured.widow_suppression);
    assert!(configured.hanging_punctuation);
    assert!(configured.optical_sizing);
    assert!(!configured.with_optical_sizing(false).optical_sizing);
}

#[test]
fn suppress_widow_latin_and_short_strings() {
    assert_eq!(suppress_widow(""), "");
    assert_eq!(suppress_widow("Hello"), "Hello");
    assert_eq!(suppress_widow("Hello world"), "Hello world");
    assert_eq!(
        suppress_widow("Alpha bravo charlie"),
        "Alpha bravo\u{00A0}charlie"
    );
    assert_eq!(
        suppress_widow("One two three four"),
        "One two three\u{00A0}four"
    );
    // Tail longer than 16 chars is left untouched.
    assert_eq!(
        suppress_widow("One two supercalifragilistic"),
        "One two supercalifragilistic"
    );
}

#[test]
fn suppress_widow_cjk_cases() {
    // Short CJK (< 4 chars) left untouched.
    assert_eq!(suppress_widow("你好"), "你好");
    assert_eq!(suppress_widow("你好。"), "你好。");

    // 4+ CJK chars bind final CJK char (+ optional trailing CJK punct) with WORD JOINER.
    assert_eq!(suppress_widow("你好世界"), "你好世\u{2060}界");
    assert_eq!(suppress_widow("你好世界。"), "你好世\u{2060}界。");
    assert_eq!(
        suppress_widow("日本語のテスト。"),
        "日本語のテス\u{2060}ト。"
    );

    // Space right before the single trailing CJK char does not insert WORD JOINER after space.
    assert_eq!(suppress_widow("你好 界"), "你好 界");
    // Three space-separated tokens use NBSP.
    assert_eq!(suppress_widow("中文 排版 测试"), "中文 排版\u{00A0}测试");
}

#[test]
fn suppress_widow_multiline_preserves_newlines_and_trailing_spaces() {
    assert_eq!(
        suppress_widow("Alpha bravo charlie   \nShort\n甲乙丙丁。\n"),
        "Alpha bravo\u{00A0}charlie   \nShort\n甲乙丙\u{2060}丁。\n"
    );
}

#[test]
fn hanging_punctuation_classification_and_ratios() {
    assert_eq!(leading_hanging_punctuation("「你好"), Some(('「', 0.5)));
    assert_eq!(leading_hanging_punctuation("“Quote"), Some(('“', 0.5)));
    assert_eq!(leading_hanging_punctuation("\"Quote"), Some(('"', 0.7)));
    assert_eq!(leading_hanging_punctuation("'Quote"), Some(('\'', 0.7)));
    assert_eq!(leading_hanging_punctuation("«Bonjour"), Some(('«', 0.7)));
    assert_eq!(leading_hanging_punctuation(" “SpaceFirst"), None);
    assert_eq!(leading_hanging_punctuation("Hello"), None);
    assert_eq!(leading_hanging_punctuation(""), None);

    assert_eq!(trailing_hanging_punctuation("你好。"), Some(('。', 0.5)));
    assert_eq!(trailing_hanging_punctuation("Hello.\n"), Some(('.', 0.5)));
    assert_eq!(
        trailing_hanging_punctuation("Hello,  \r\n"),
        Some((',', 0.5))
    );
    assert_eq!(
        trailing_hanging_punctuation("Quote\"\u{2028}"),
        Some(('"', 0.7))
    );
    assert_eq!(trailing_hanging_punctuation("French» "), Some(('»', 0.7)));
    assert_eq!(trailing_hanging_punctuation("Plain"), None);
    assert_eq!(trailing_hanging_punctuation("   \n"), None);
}

#[test]
fn label_layout_overhang_accessors() {
    let paragraph = Paragraph {
        lines: Vec::new(),
        height: 16.0,
        width: 0.0,
        default_line_height: 16.0,
        fonts: Vec::new(),
        utf16_len: 0,
    };
    let layout =
        LabelLayout::new("hi", paragraph, 0.0, 0.0, Vec::new()).with_optical_overhangs(vec![
            LineOpticalOverhang {
                leading: 3.5,
                trailing: 2.0,
            },
        ]);
    assert_eq!(
        layout.optical_overhangs(),
        &[LineOpticalOverhang {
            leading: 3.5,
            trailing: 2.0,
        }]
    );
    assert_eq!(
        layout.line_overhang(0),
        LineOpticalOverhang {
            leading: 3.5,
            trailing: 2.0,
        }
    );
    assert_eq!(layout.line_overhang(1), LineOpticalOverhang::default());
}

#[cfg(target_os = "macos")]
mod macos_tests {
    use std::num::NonZeroUsize;
    use tekes_ui_text::{
        LabelOptions, LabelOverflow, LineOpticalOverhang, ShapeOptions, Shaper, TextStyle,
        TypographyOptions,
        coretext::{CoreTextFonts, CoreTextShaper},
        suppress_widow,
    };

    #[test]
    fn default_typography_matches_shape_label_exactly() {
        let mut shaper = CoreTextShaper::new(CoreTextFonts::new());
        let style = TextStyle::system(15.0);
        for text in [
            "",
            "Plain text",
            "“Quoted alpha bravo charlie delta”",
            "甲乙丙丁戊己庚辛壬癸。",
            "First\nSecond\nThird",
        ] {
            for width in [None, Some(90.0), Some(240.0)] {
                let shape = ShapeOptions {
                    width,
                    line_spacing: 2.0,
                };
                for options in [
                    LabelOptions::default(),
                    LabelOptions {
                        max_lines: NonZeroUsize::new(1),
                        overflow: LabelOverflow::Clip,
                    },
                    LabelOptions {
                        max_lines: NonZeroUsize::new(2),
                        overflow: LabelOverflow::TailEllipsis,
                    },
                ] {
                    let expected = shaper.shape_label(text, &style, &shape, options);
                    let actual = shaper.shape_label_with_typography(
                        text,
                        &style,
                        &shape,
                        options,
                        TypographyOptions::default(),
                    );
                    assert_eq!(actual, expected);
                }
            }
        }
    }

    #[test]
    fn widow_suppression_prevents_lone_latin_tail_word() {
        let mut shaper = CoreTextShaper::new(CoreTextFonts::new());
        let style = TextStyle::system(14.0);
        let prefix = shaper.shape("Alpha bravo charlie", &style, &ShapeOptions::default());
        let full = "Alpha bravo charlie delta";
        let wrap_width = prefix.lines[0].width_trimmed + 4.0;
        let shape = ShapeOptions::with_width(wrap_width);

        let plain = shaper.shape_label(full, &style, &shape, LabelOptions::default());
        assert_eq!(plain.paragraph().lines.len(), 2);
        assert_eq!(
            plain.source()[plain.paragraph().lines[1].bytes.clone()].trim(),
            "delta"
        );

        let crafted = shaper.shape_label_with_typography(
            full,
            &style,
            &shape,
            LabelOptions::default(),
            TypographyOptions::default().with_widow_suppression(true),
        );
        assert_eq!(crafted.source(), full);
        assert_eq!(crafted.paragraph().lines.len(), 2);
        let effective = suppress_widow(full);
        let tail_line = &effective[crafted.paragraph().lines[1].bytes.clone()];
        assert!(
            tail_line.contains("charlie") && tail_line.contains("delta"),
            "expected charlie and delta together on final line, got {tail_line:?}"
        );
    }

    #[test]
    fn widow_suppression_prevents_lone_cjk_tail_char() {
        let mut shaper = CoreTextShaper::new(CoreTextFonts::new());
        let style = TextStyle::system(14.0);
        let w9 = shaper
            .shape("甲乙丙丁戊己庚辛壬", &style, &ShapeOptions::default())
            .lines[0]
            .width_trimmed;
        let full = "甲乙丙丁戊己庚辛壬癸";
        let w10 = shaper.shape(full, &style, &ShapeOptions::default()).lines[0].width_trimmed;
        let shape = ShapeOptions::with_width((w9 + w10) * 0.5);

        let plain = shaper.shape_label(full, &style, &shape, LabelOptions::default());
        assert_eq!(plain.paragraph().lines.len(), 2);
        assert_eq!(
            &plain.source()[plain.paragraph().lines[1].bytes.clone()],
            "癸"
        );

        let crafted = shaper.shape_label_with_typography(
            full,
            &style,
            &shape,
            LabelOptions::default(),
            TypographyOptions::default().with_widow_suppression(true),
        );
        assert_eq!(crafted.source(), full);
        assert_eq!(crafted.paragraph().lines.len(), 2);
        let effective = suppress_widow(full);
        let tail_line = &effective[crafted.paragraph().lines[1].bytes.clone()];
        assert!(
            tail_line.contains("壬\u{2060}癸"),
            "expected final two CJK chars bound together, got {tail_line:?}"
        );
    }

    #[test]
    fn hanging_punctuation_shifts_leading_quote_and_sets_overhang() {
        let mut shaper = CoreTextShaper::new(CoreTextFonts::new());
        let style = TextStyle::system(16.0);
        let shape = ShapeOptions::with_width(400.0);
        let typo = TypographyOptions::default().with_hanging_punctuation(true);

        for text in ["“Hello, world.”", "「中文排版。」"] {
            let baseline = shaper.shape_label(text, &style, &shape, LabelOptions::default());
            let base_first_x = baseline.paragraph().lines[0].runs[0].glyphs[0].x;
            let layout = shaper.shape_label_with_typography(
                text,
                &style,
                &shape,
                LabelOptions::default(),
                typo,
            );
            assert_eq!(layout.source(), text);
            assert_eq!(layout.optical_overhangs().len(), 1);
            let overhang = layout.line_overhang(0);
            assert!(
                overhang.leading > 0.0,
                "expected positive leading overhang for {text:?}"
            );
            assert!(
                overhang.trailing > 0.0,
                "expected positive trailing overhang for {text:?}"
            );
            let first_glyph = &layout.paragraph().lines[0].runs[0].glyphs[0];
            assert!(
                first_glyph.x < 0.0 && first_glyph.x < base_first_x,
                "expected leading quote glyph shifted left (x < 0.0 and < {base_first_x}) for {text:?}, got {}",
                first_glyph.x
            );
            assert!((first_glyph.x - (base_first_x - overhang.leading)).abs() < 1e-6);
            assert_eq!(layout.line_overhang(5), LineOpticalOverhang::default());
        }
    }

    #[test]
    fn optical_sizing_shapes_small_and_display_sizes_cleanly() {
        let mut shaper = CoreTextShaper::new(CoreTextFonts::new());
        let typo = TypographyOptions::default().with_optical_sizing(true);
        let shape = ShapeOptions::with_width(320.0);
        let text = "Optical sizing craft 11pt & 36pt";

        for size in [11.0_f32, 36.0_f32] {
            let layout = shaper.shape_label_with_typography(
                text,
                &TextStyle::system(size),
                &shape,
                LabelOptions::default(),
                typo,
            );
            assert_eq!(layout.source(), text);
            assert!(!layout.paragraph().lines.is_empty());
            assert!(layout.width() > 0.0 && layout.height() > 0.0);
            assert!(!layout.paragraph().fonts.is_empty());
            assert_eq!(layout.paragraph().fonts[0].size, f64::from(size));
        }
    }
}
