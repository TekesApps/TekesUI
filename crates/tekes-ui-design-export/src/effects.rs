//! Compile local component-feedback and elevation bindings from authoritative JSON.
use serde_json::Value;
use std::fmt::Write;

const ROLES: [&str; 5] = [
    "button_hover",
    "button_press",
    "switch_thumb",
    "disclosure_reveal",
    "overlay_presence",
];

pub(crate) fn validate(p: &Value) -> Vec<String> {
    let mut errors = Vec::new();
    let help_delay = &p["interaction"]["tooltip"]["content_help"]["hover_delay_seconds"];
    if !help_delay.is_null()
        && !help_delay
            .as_f64()
            .is_some_and(|v| v.is_finite() && v >= 0.)
    {
        errors.push("tooltip help: finite nonnegative hover delay required".into());
    }

    let period = p["motion"]["continuous"]["indeterminate_rotation_period_seconds"].as_f64();
    if !period.is_some_and(|n| n.is_finite() && n > 0. && (n as f32).is_finite() && (n as f32) > 0.)
    {
        errors.push("indeterminate rotation: finite positive representable period required".into());
    }

    for role in ROLES {
        let binding = &p["motion"]["control_transitions"][role];
        let duration = binding["duration"]
            .as_str()
            .and_then(|id| p["motion"]["control_duration"][id].as_f64());
        let curve = binding["easing"]
            .as_str()
            .and_then(|id| p["motion"]["easing"][id].as_array());
        if !duration.is_some_and(|n| n.is_finite() && (0.0..=1.0).contains(&n)) {
            errors.push(format!(
                "control transition {role}: valid bound duration required"
            ));
        }
        if !curve.is_some_and(|v| {
            v.len() == 4
                && v.iter().all(|n| {
                    n.as_f64()
                        .is_some_and(|v| v.is_finite() && (0.0..=1.0).contains(&v))
                })
        }) {
            errors.push(format!(
                "control transition {role}: valid bound cubic easing required"
            ));
        }
    }
    if !p["layout"]["boundary_styles"]["focus"]["antialias_guard_physical_pixels"]
        .as_f64()
        .is_some_and(|v| v.is_finite() && (0.0..=4.0).contains(&v))
    {
        errors.push("focus: finite physical-pixel antialias guard required".into());
    }
    for role in [
        "action-primary",
        "action-quiet",
        "action-panel",
        "required-input",
        "selected",
        "error",
    ] {
        for contrast in ["normal", "increased"] {
            let value = p["layout"]["control_emphasis"]["boundary_roles"][role][contrast].as_str();
            if !matches!(
                value,
                Some("none" | "fill" | "border" | "input-border" | "status-failed")
            ) {
                errors.push(format!(
                    "control emphasis {role}/{contrast}: supported boundary required"
                ));
            }
        }
    }
    let elevation = &p["layout"]["elevation"];
    for (key, expected) in [
        ("unit", "logical-pt"),
        (
            "blur_model",
            "gaussian-sigma-equals-css-box-shadow-blur-radius-divided-by-two",
        ),
        ("layer_order", "front-to-back"),
    ] {
        if elevation[key].as_str() != Some(expected) {
            errors.push(format!("elevation {key}: unsupported rendering contract"));
        }
    }
    for role in ["menu", "popover", "dialog", "panel"] {
        if !matches!(
            elevation["roles"][role].as_str(),
            Some("card" | "floating" | "modal" | "none")
        ) {
            errors.push(format!("elevation role {role}: known level required"));
        }
    }
    for level in ["card", "floating", "modal"] {
        for mode in ["light", "dark"] {
            let Some(layers) = elevation["levels"][level][mode].as_array() else {
                errors.push(format!("elevation {level}/{mode}: layers required"));
                continue;
            };
            let valid_count = if level == "card" {
                layers.len() <= 2
            } else {
                layers.len() == 2
            };
            if !valid_count {
                errors.push(format!("elevation {level}/{mode}: two layers required"));
            }
            for layer in layers {
                let finite = |key: &str| {
                    layer[key]
                        .as_f64()
                        .is_some_and(|n| n.is_finite() && n.abs() <= 512.)
                };
                if !finite("blur_radius")
                    || !finite("spread")
                    || layer["blur_radius"].as_f64().unwrap_or(-1.) < 0.
                    || !layer["alpha"]
                        .as_f64()
                        .is_some_and(|a| (0.0..=1.0).contains(&a))
                    || !layer["offset"].as_array().is_some_and(|a| {
                        a.len() == 2
                            && a.iter().all(|v| {
                                v.as_f64().is_some_and(|n| n.is_finite() && n.abs() <= 512.)
                            })
                    })
                    || layer["color"].as_str() != Some("shadow-ink")
                {
                    errors.push(format!("elevation {level}/{mode}: invalid Gaussian layer"));
                }
            }
        }
    }
    if elevation["increased_contrast"]["shadow"] != "none" {
        errors.push(
            "increased contrast must retain explicit boundaries without relying on shadows".into(),
        );
    }
    errors
}

pub(crate) fn generate(p: &Value, out: &mut String) {
    writeln!(
        out,
        "pub const INDETERMINATE_ROTATION_PERIOD_SECONDS:f32={};",
        crate::bits(&p["motion"]["continuous"]["indeterminate_rotation_period_seconds"])
    )
    .unwrap();
    let delay = &p["interaction"]["tooltip"]["content_help"]["hover_delay_seconds"];
    if delay.is_number() {
        writeln!(
            out,
            "pub fn tooltip_hover_delay()->Option<f32>{{Some({})}}",
            crate::bits(delay)
        )
        .unwrap();
    } else {
        out.push_str("pub fn tooltip_hover_delay()->Option<f32>{None}\n");
    }

    writeln!(
        out,
        "pub const FOCUS_ANTIALIAS_GUARD_PHYSICAL_PIXELS:f32={};",
        crate::bits(&p["layout"]["boundary_styles"]["focus"]["antialias_guard_physical_pixels"])
    )
    .unwrap();
    out.push_str("pub fn control_boundary(role:&str,theme:crate::Theme)->Option<&'static str>{let increased=matches!(theme.contrast,crate::Contrast::Increased);match(role,increased){\n");
    for role in [
        "action-primary",
        "action-quiet",
        "action-panel",
        "required-input",
        "selected",
        "error",
    ] {
        for (contrast, increased) in [("normal", false), ("increased", true)] {
            let value = p["layout"]["control_emphasis"]["boundary_roles"][role][contrast]
                .as_str()
                .unwrap();
            writeln!(out, "({role:?},{increased})=>Some({value:?}),").unwrap();
        }
    }
    out.push_str("_=>None,}}\n");
    out.push_str("pub fn control_duration(role:&str)->Option<f32>{match role{\n");
    for role in ROLES {
        let binding = &p["motion"]["control_transitions"][role];
        let key = binding["duration"].as_str().unwrap();
        writeln!(
            out,
            "{role:?}=>Some({}),",
            crate::bits(&p["motion"]["control_duration"][key])
        )
        .unwrap();
    }
    out.push_str("_=>None,}}\npub fn control_easing(role:&str)->Option<[f32;4]>{match role{\n");
    for role in ROLES {
        let key = p["motion"]["control_transitions"][role]["easing"]
            .as_str()
            .unwrap();
        let values = p["motion"]["easing"][key]
            .as_array()
            .unwrap()
            .iter()
            .map(crate::bits)
            .collect::<Vec<_>>()
            .join(",");
        writeln!(out, "{role:?}=>Some([{values}]),").unwrap();
    }
    out.push_str("_=>None,}}\n#[derive(Clone,Copy,Debug,PartialEq)] pub struct ShadowLayer { pub offset_x:f32,pub offset_y:f32,pub blur_radius:f32,pub spread:f32,pub alpha:f32,pub color:&'static str }\n");
    for level in ["card", "floating", "modal"] {
        for mode in ["light", "dark"] {
            writeln!(
                out,
                "const SHADOW_{}_{}:&[ShadowLayer]=&[",
                level.to_uppercase(),
                mode.to_uppercase()
            )
            .unwrap();
            for layer in p["layout"]["elevation"]["levels"][level][mode]
                .as_array()
                .unwrap()
            {
                writeln!(out,"ShadowLayer{{offset_x:{},offset_y:{},blur_radius:{},spread:{},alpha:{},color:\"shadow-ink\"}},",
                    crate::bits(&layer["offset"][0]),crate::bits(&layer["offset"][1]),crate::bits(&layer["blur_radius"]),crate::bits(&layer["spread"]),crate::bits(&layer["alpha"])).unwrap();
            }
            out.push_str("];\n");
        }
    }
    out.push_str("pub fn elevation(role:&str,theme:crate::Theme)->&'static[ShadowLayer]{if matches!(theme.contrast,crate::Contrast::Increased){return &[];}match(role,theme.appearance){\n");
    for role in ["menu", "popover", "dialog", "panel"] {
        let level = p["layout"]["elevation"]["roles"][role]
            .as_str()
            .unwrap_or("none");
        if level == "none" {
            continue;
        }
        for (mode, appearance) in [("light", "Light"), ("dark", "Dark")] {
            writeln!(
                out,
                "({role:?},crate::Appearance::{appearance})=>SHADOW_{}_{},",
                level.to_uppercase(),
                mode.to_uppercase()
            )
            .unwrap();
        }
    }
    out.push_str("_=>&[],}}\n");
}

#[cfg(test)]
mod tests {
    #[test]
    fn invalid_or_missing_shared_emphasis_cannot_silently_fall_back() {
        let document: serde_json::Value =
            serde_json::from_str(include_str!("../../../design/tokens.json")).unwrap();
        let mut proposal = document["proposal"].clone();
        assert!(super::validate(&proposal).is_empty());
        proposal["layout"]["control_emphasis"]["boundary_roles"]["action-quiet"]["normal"] =
            serde_json::json!("separator-typo");
        assert!(
            super::validate(&proposal)
                .iter()
                .any(|e| e.contains("action-quiet/normal"))
        );
        proposal["layout"]["control_emphasis"]["boundary_roles"]
            .as_object_mut()
            .unwrap()
            .remove("required-input");
        assert!(
            super::validate(&proposal)
                .iter()
                .any(|e| e.contains("required-input"))
        );
    }
}

#[cfg(test)]
mod content_help_tests {
    #[test]
    fn help_dwell_is_bound_to_json_and_rejects_invalid_values() {
        let mut document: serde_json::Value =
            serde_json::from_str(include_str!("../../../design/tokens.json")).unwrap();
        let path =
            &document["proposal"]["interaction"]["tooltip"]["content_help"]["hover_delay_seconds"];
        assert_eq!(path.as_f64(), Some(0.5));
        let mut out = String::new();
        super::generate(&document["proposal"], &mut out);
        assert!(out.contains("pub fn tooltip_hover_delay()"));
        for value in [serde_json::json!(-1.), serde_json::json!("500ms")] {
            document["proposal"]["interaction"]["tooltip"]["content_help"]["hover_delay_seconds"] =
                value;
            assert!(
                super::validate(&document["proposal"])
                    .iter()
                    .any(|s| s.contains("hover delay"))
            );
        }
        document["proposal"]["interaction"]["tooltip"]
            .as_object_mut()
            .unwrap()
            .remove("content_help");
        assert!(
            !super::validate(&document["proposal"])
                .iter()
                .any(|s| s.contains("hover delay"))
        );
        let mut out = String::new();
        super::generate(&document["proposal"], &mut out);
        assert!(out.contains("pub fn tooltip_hover_delay()->Option<f32>{None}"));
    }
}
