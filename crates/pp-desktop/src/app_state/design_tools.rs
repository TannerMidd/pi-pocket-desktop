//! Pure helpers and state types for Design Canvas tools:
//! viewport zoom/custom sizing (P-220), version compare (P-221), deck slides (P-222),
//! text edits dock (P-224), and tweaks manifest/values (P-225).

use std::collections::HashSet;
use std::hash::{Hash, Hasher};

use pp_protocol::types::ConversationId;
use serde_json::{Map, Value};

/// Server-enforced bounds for `WIDTHxHEIGHT` viewports (`src/server/design/render.ts`).
pub const DESIGN_VIEWPORT_MIN_W: u32 = 320;
pub const DESIGN_VIEWPORT_MAX_W: u32 = 2560;
pub const DESIGN_VIEWPORT_MIN_H: u32 = 240;
pub const DESIGN_VIEWPORT_MAX_H: u32 = 2560;

/// Discrete zoom steps matching Pi Pocket Web (`devices.js:ZOOMS`).
pub const DESIGN_ZOOM_STEPS: &[f32] = &[0.25, 0.33, 0.5, 0.67, 0.75, 1.0, 1.25, 1.5, 2.0];

/// Max knobs kept from a design's `pocket-tweaks` manifest (`tweaks.js:MAX_KNOBS`).
pub const DESIGN_MAX_KNOBS: usize = 40;

pub fn clamp_viewport_width(raw: u32) -> u32 {
    raw.clamp(DESIGN_VIEWPORT_MIN_W, DESIGN_VIEWPORT_MAX_W)
}

pub fn clamp_viewport_height(raw: u32) -> u32 {
    raw.clamp(DESIGN_VIEWPORT_MIN_H, DESIGN_VIEWPORT_MAX_H)
}

/// Preview zoom mode on the Design Canvas (P-220).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum DesignZoom {
    #[default]
    Fit,
    Scale(f32),
}

impl DesignZoom {
    pub fn factor(self) -> Option<f32> {
        match self {
            Self::Fit => None,
            Self::Scale(s) => Some(s),
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Fit => "Fit".to_string(),
            Self::Scale(s) => format!("{}%", (s * 100.0).round() as u32),
        }
    }

    /// Walks up to the next discrete zoom step (matching `devices.js:stepZoom(scale, 1)`).
    pub fn step_in(self) -> Self {
        let cur = match self {
            Self::Fit => 1.0,
            Self::Scale(s) => s,
        };
        let next = DESIGN_ZOOM_STEPS
            .iter()
            .copied()
            .find(|&step| step > cur + 0.005)
            .unwrap_or(*DESIGN_ZOOM_STEPS.last().unwrap_or(&2.0));
        Self::Scale(next)
    }

    /// Walks down to the previous discrete zoom step (matching `devices.js:stepZoom(scale, -1)`).
    pub fn step_out(self) -> Self {
        let cur = match self {
            Self::Fit => 1.0,
            Self::Scale(s) => s,
        };
        let next = DESIGN_ZOOM_STEPS
            .iter()
            .rev()
            .copied()
            .find(|&step| step < cur - 0.005)
            .unwrap_or(*DESIGN_ZOOM_STEPS.first().unwrap_or(&0.25));
        Self::Scale(next)
    }

    /// Toggles between `Fit` and `100%` (matching `devices.js:nextZoom`).
    pub fn toggle_fit_100(self) -> Self {
        match self {
            Self::Fit => Self::Scale(1.0),
            Self::Scale(_) => Self::Fit,
        }
    }
}

/// Side-by-side PNG comparison state for two versions of the active design (P-221).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DesignCompareState {
    pub active: bool,
    pub left: u32,
    pub right: u32,
}

/// Active auxiliary dock inside the Design Canvas tab (P-224, P-225).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DesignCanvasDock {
    #[default]
    None,
    Tweaks,
    Edits,
}

/// One queued text edit on a design artifact version (P-224, matching `edits.js`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignTextEdit {
    pub selector: String,
    pub pid: Option<String>,
    pub before: String,
    pub after: String,
}

impl DesignTextEdit {
    fn key(&self) -> (&str, &str) {
        (self.pid.as_deref().unwrap_or(""), self.selector.as_str())
    }
}

/// Adds or merges one text edit into `list` following `edits.js:addEdit`:
/// - a second edit of the same `(pid, selector)` keeps the first `before` and updates `after`;
/// - an edit whose `before == after` is dropped.
pub fn add_design_text_edit(list: &mut Vec<DesignTextEdit>, edit: DesignTextEdit) {
    if let Some(pos) = list.iter().position(|e| e.key() == edit.key()) {
        let original_before = list[pos].before.clone();
        if original_before == edit.after {
            list.remove(pos);
        } else {
            list[pos].after = edit.after;
        }
        return;
    }
    if edit.before != edit.after {
        list.push(edit);
    }
}

/// One select option in a `pocket-tweaks` knob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignTweakOption {
    pub value: String,
    pub label: String,
}

/// Typed kind of a `pocket-tweaks` knob (matching `tweaks.js:KNOB_TYPES`).
#[derive(Debug, Clone, PartialEq)]
pub enum DesignTweakKind {
    Range {
        min: f64,
        max: f64,
        step: f64,
        unit: String,
    },
    Color,
    Select {
        options: Vec<DesignTweakOption>,
    },
    Toggle,
    Text {
        unit: String,
    },
}

/// One normalized knob from `<script type="application/json" id="pocket-tweaks">`.
#[derive(Debug, Clone, PartialEq)]
pub struct DesignTweakKnob {
    pub name: String,
    pub label: String,
    pub kind: DesignTweakKind,
    pub default_value: Value,
}

fn clip_str(raw: &str, max_chars: usize) -> String {
    raw.chars().take(max_chars).collect()
}

/// Validates a tweak name according to `tweaks.js:normalizeKnobs` and `design.ts:cleanTweaks`.
pub fn is_valid_tweak_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 80 {
        return false;
    }
    if let Some(rest) = name.strip_prefix("--") {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    } else {
        let mut bytes = name.bytes();
        bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
            && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    }
}

fn clean_f64_value(v: f64) -> Value {
    if v.fract() == 0.0 && v.abs() < 9.0e15 {
        Value::Number(serde_json::Number::from(v as i64))
    } else {
        serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number)
    }
}

/// Extracts and normalizes knobs from `<script type="application/json" id="pocket-tweaks">…</script>`.
pub fn parse_tweaks_manifest(html: &str) -> Vec<DesignTweakKnob> {
    let Some(json_text) = extract_script_by_id(html, "pocket-tweaks") else {
        return Vec::new();
    };
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(json_text.trim()) else {
        return Vec::new();
    };
    normalize_tweak_knobs(&items)
}

fn extract_script_by_id<'a>(html: &'a str, target_id: &str) -> Option<&'a str> {
    let lower = html.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(rel_start) = lower[search_from..].find("<script") {
        let tag_start = search_from + rel_start;
        let Some(rel_gt) = lower[tag_start..].find('>') else {
            break;
        };
        let open_end = tag_start + rel_gt + 1;
        let open_tag = &lower[tag_start..open_end];
        let has_id = open_tag.contains(&format!("id=\"{target_id}\""))
            || open_tag.contains(&format!("id='{target_id}'"))
            || open_tag.contains(&format!("id={target_id} "))
            || open_tag.contains(&format!("id={target_id}>"));
        if has_id {
            let close_rel = lower[open_end..].find("</script")?;
            return Some(&html[open_end..open_end + close_rel]);
        }
        search_from = open_end;
    }
    None
}

/// Normalizes a raw JSON array of tweak knob specs (matching `tweaks.js:normalizeKnobs`).
pub fn normalize_tweak_knobs(items: &[Value]) -> Vec<DesignTweakKnob> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();

    for item in items.iter().take(DESIGN_MAX_KNOBS) {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let name = obj
            .get("name")
            .and_then(Value::as_str)
            .map(|s| clip_str(s.trim(), 100))
            .unwrap_or_default();
        if !is_valid_tweak_name(&name) || !seen.insert(name.clone()) {
            continue;
        }
        let kind_str = obj.get("type").and_then(Value::as_str).unwrap_or("");
        let label = obj
            .get("label")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(|s| clip_str(s.trim(), 60))
            .unwrap_or_else(|| clip_str(name.trim_start_matches("--"), 60));

        let (kind, default_value) = match kind_str {
            "range" => {
                let min = obj
                    .get("min")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite())
                    .unwrap_or(0.0);
                let max = obj
                    .get("max")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite())
                    .unwrap_or_else(|| (min + 1.0).max(100.0))
                    .max(min);
                let step = obj
                    .get("step")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .unwrap_or_else(|| ((max - min) / 100.0).max(0.01));
                let unit = obj
                    .get("unit")
                    .and_then(Value::as_str)
                    .map(|s| clip_str(s, 8))
                    .unwrap_or_default();
                let val = obj
                    .get("value")
                    .and_then(Value::as_f64)
                    .filter(|v| v.is_finite())
                    .unwrap_or(min)
                    .clamp(min, max);
                (
                    DesignTweakKind::Range {
                        min,
                        max,
                        step,
                        unit,
                    },
                    clean_f64_value(val),
                )
            }
            "select" => {
                let options: Vec<DesignTweakOption> = obj
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .take(50)
                            .filter_map(|opt| match opt {
                                Value::Object(m) => {
                                    let val = m.get("value").and_then(Value::as_str)?;
                                    let lbl = m.get("label").and_then(Value::as_str).unwrap_or(val);
                                    Some(DesignTweakOption {
                                        value: clip_str(val, 200),
                                        label: clip_str(lbl, 80),
                                    })
                                }
                                Value::String(s) => Some(DesignTweakOption {
                                    value: clip_str(s, 200),
                                    label: clip_str(s, 80),
                                }),
                                Value::Number(n) => {
                                    let s = n.to_string();
                                    Some(DesignTweakOption {
                                        value: clip_str(&s, 200),
                                        label: clip_str(&s, 80),
                                    })
                                }
                                _ => None,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let val = obj
                    .get("value")
                    .and_then(Value::as_str)
                    .map(|s| clip_str(s, 200))
                    .or_else(|| options.first().map(|o| o.value.clone()))
                    .unwrap_or_default();
                (DesignTweakKind::Select { options }, Value::String(val))
            }
            "toggle" => {
                let val = obj.get("value").and_then(Value::as_bool).unwrap_or(false);
                (DesignTweakKind::Toggle, Value::Bool(val))
            }
            "color" => {
                let val = obj
                    .get("value")
                    .and_then(Value::as_str)
                    .map(|s| clip_str(s, 500))
                    .unwrap_or_else(|| "#000000".to_string());
                (DesignTweakKind::Color, Value::String(val))
            }
            "text" => {
                let val = obj
                    .get("value")
                    .and_then(Value::as_str)
                    .map(|s| clip_str(s, 500))
                    .unwrap_or_default();
                let unit = obj
                    .get("unit")
                    .and_then(Value::as_str)
                    .map(|s| clip_str(s, 8))
                    .unwrap_or_default();
                (DesignTweakKind::Text { unit }, Value::String(val))
            }
            _ => continue,
        };

        out.push(DesignTweakKnob {
            name,
            label,
            kind,
            default_value,
        });
    }

    out
}

/// Coerces an arbitrary JSON value to fit `knob` (matching `tweaks.js:coerce`).
pub fn coerce_tweak_value(knob: &DesignTweakKnob, raw: &Value) -> Option<Value> {
    match &knob.kind {
        DesignTweakKind::Range { min, max, .. } => {
            let num = match raw {
                Value::Number(n) => n.as_f64(),
                Value::String(s) if !s.trim().is_empty() => s.trim().parse::<f64>().ok(),
                _ => None,
            }?;
            if !num.is_finite() {
                return None;
            }
            Some(clean_f64_value(num.clamp(*min, *max)))
        }
        DesignTweakKind::Toggle => raw.as_bool().map(Value::Bool),
        DesignTweakKind::Select { options } => {
            let s = raw.as_str()?;
            options
                .iter()
                .any(|o| o.value == s)
                .then(|| Value::String(s.to_string()))
        }
        DesignTweakKind::Color => {
            let s = raw.as_str()?.trim();
            let hex = s.strip_prefix('#')?;
            ((3..=8).contains(&hex.len()) && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| Value::String(s.to_string()))
        }
        DesignTweakKind::Text { .. } => raw.as_str().map(|s| Value::String(clip_str(s, 500))),
    }
}

/// Human-readable representation of a knob value (matching `tweaks.js:show`).
pub fn format_tweak_display(knob: &DesignTweakKnob, value: &Value) -> String {
    match &knob.kind {
        DesignTweakKind::Toggle => {
            if value.as_bool().unwrap_or(false) {
                "on".to_string()
            } else {
                "off".to_string()
            }
        }
        DesignTweakKind::Range { unit, .. } => {
            if let Some(n) = value.as_f64() {
                let rounded = (n * 1000.0).round() / 1000.0;
                if rounded.fract() == 0.0 {
                    format!("{}{unit}", rounded as i64)
                } else {
                    format!("{rounded}{unit}")
                }
            } else {
                value.to_string()
            }
        }
        _ => match value {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        },
    }
}

/// Returns the `(knob, current_value)` pairs whose working value differs from the knob's default.
pub fn changed_tweak_knobs<'a>(
    knobs: &'a [DesignTweakKnob],
    values: &'a Map<String, Value>,
) -> Vec<(&'a DesignTweakKnob, &'a Value)> {
    knobs
        .iter()
        .filter_map(|k| {
            let v = values.get(&k.name)?;
            (v != &k.default_value).then_some((k, v))
        })
        .collect()
}

/// Counts `<section ... class="...slide...">` elements in a deck HTML document (P-222).
pub fn count_deck_slides_in_html(html: &str) -> u32 {
    let lower = html.to_ascii_lowercase();
    let mut count: u32 = 0;
    let mut pos = 0;
    while let Some(rel) = lower[pos..].find("<section") {
        let start = pos + rel;
        let after = start + "<section".len();
        let next_byte = lower.as_bytes().get(after).copied();
        if !matches!(next_byte, Some(b' ' | b'\t' | b'\n' | b'\r' | b'>')) {
            pos = after;
            continue;
        }
        let Some(rel_gt) = lower[after..].find('>') else {
            break;
        };
        let tag = &lower[start..after + rel_gt];
        if has_html_class_token(tag, "slide") {
            count = count.saturating_add(1);
        }
        pos = after + rel_gt + 1;
    }
    count
}

fn has_html_class_token(open_tag_lower: &str, token: &str) -> bool {
    for quote in ['"', '\''] {
        let needle = format!("class={quote}");
        if let Some(idx) = open_tag_lower.find(&needle) {
            let val_start = idx + needle.len();
            if let Some(end_rel) = open_tag_lower[val_start..].find(quote) {
                let classes = &open_tag_lower[val_start..val_start + end_rel];
                if classes.split_ascii_whitespace().any(|c| c == token) {
                    return true;
                }
            }
        }
    }
    false
}

/// Computes a deterministic preview cache key.
/// When `slide` and `tweaks` are `None` (or empty), matches the legacy key format
/// `design:{conv_id}:{artifact_id}:{version}:{viewport}`.
pub fn design_preview_cache_key(
    conv_id: ConversationId,
    artifact_id: &str,
    version: u32,
    viewport: &str,
    slide: Option<u32>,
    tweaks: Option<&Value>,
) -> String {
    let mut key = format!("design:{conv_id}:{artifact_id}:{version}:{viewport}");
    if let Some(s) = slide.filter(|s| *s > 1) {
        key.push_str(&format!(":s{s}"));
    }
    if let Some(obj) = tweaks.and_then(Value::as_object).filter(|o| !o.is_empty()) {
        let mut pairs: Vec<(&String, String)> =
            obj.iter().map(|(k, v)| (k, v.to_string())).collect();
        pairs.sort_by(|a, b| a.0.cmp(b.0));
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for (k, v) in pairs {
            k.hash(&mut hasher);
            v.hash(&mut hasher);
        }
        key.push_str(&format!(":t{:08x}", hasher.finish() as u32));
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn zoom_steps_and_fit_toggle() {
        assert_eq!(DesignZoom::Fit.label(), "Fit");
        assert_eq!(DesignZoom::Fit.toggle_fit_100(), DesignZoom::Scale(1.0));
        assert_eq!(DesignZoom::Scale(1.0).label(), "100%");
        assert_eq!(DesignZoom::Scale(1.0).toggle_fit_100(), DesignZoom::Fit);
        assert_eq!(DesignZoom::Scale(1.0).step_in(), DesignZoom::Scale(1.25));
        assert_eq!(DesignZoom::Scale(1.0).step_out(), DesignZoom::Scale(0.75));
        assert_eq!(DesignZoom::Scale(2.0).step_in(), DesignZoom::Scale(2.0));
        assert_eq!(DesignZoom::Scale(0.25).step_out(), DesignZoom::Scale(0.25));
    }

    #[test]
    fn text_edits_merge_and_drop_when_reverted() {
        let mut list = Vec::new();
        add_design_text_edit(
            &mut list,
            DesignTextEdit {
                selector: "h1.hero".into(),
                pid: Some("hero-title".into()),
                before: "Old".into(),
                after: "Mid".into(),
            },
        );
        assert_eq!(list.len(), 1);
        // Second edit of same element keeps original `before` and updates `after`.
        add_design_text_edit(
            &mut list,
            DesignTextEdit {
                selector: "h1.hero".into(),
                pid: Some("hero-title".into()),
                before: "Mid".into(),
                after: "Final".into(),
            },
        );
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].before, "Old");
        assert_eq!(list[0].after, "Final");

        // Reverting back to original `before` drops the entry.
        add_design_text_edit(
            &mut list,
            DesignTextEdit {
                selector: "h1.hero".into(),
                pid: Some("hero-title".into()),
                before: "Final".into(),
                after: "Old".into(),
            },
        );
        assert!(list.is_empty());
    }

    #[test]
    fn parse_tweaks_manifest_supports_all_five_knob_types() {
        let html = r##"<!doctype html><html><body>
<script type="application/json" id="pocket-tweaks">[
  {"name": "--color-accent", "label": "Accent", "type": "color", "value": "#3557a5"},
  {"name": "--radius-card", "label": "Corners", "type": "range", "min": 0, "max": 24, "step": 2, "unit": "px", "value": 8},
  {"name": "density", "label": "Density", "type": "select", "options": ["compact", {"value": "cozy", "label": "Cozy"}], "value": "cozy"},
  {"name": "showGrid", "label": "Show grid", "type": "toggle", "value": true},
  {"name": "headline", "label": "Headline", "type": "text", "value": "Hello"},
  {"name": "bad name!", "type": "text", "value": "dropped"},
  {"name": "unknownType", "type": "slider", "value": 1}
]</script></body></html>"##;
        let knobs = parse_tweaks_manifest(html);
        assert_eq!(knobs.len(), 5);
        assert_eq!(knobs[0].name, "--color-accent");
        assert_eq!(format_tweak_display(&knobs[1], &json!(8)), "8px");
        assert_eq!(format_tweak_display(&knobs[3], &json!(true)), "on");
        assert_eq!(format_tweak_display(&knobs[3], &json!(false)), "off");
        assert_eq!(coerce_tweak_value(&knobs[1], &json!(100)), Some(json!(24)));
        assert_eq!(coerce_tweak_value(&knobs[0], &json!("not-hex")), None);
        assert_eq!(
            coerce_tweak_value(&knobs[2], &json!("compact")),
            Some(json!("compact"))
        );
        assert_eq!(coerce_tweak_value(&knobs[2], &json!("invalid")), None);
    }

    #[test]
    fn count_deck_slides_counts_only_slide_sections() {
        let html = r#"<!doctype html><body>
            <section class="slide active">1</section>
            <section class="notes">ignore</section>
            <section class="hero slide">2</section>
            <section class="slideshow">ignore</section>
            <section class='slide'>3</section>
        </body>"#;
        assert_eq!(count_deck_slides_in_html(html), 3);
    }

    #[test]
    fn cache_key_matches_legacy_without_extras_and_distinguishes_slide_and_tweaks() {
        let base = design_preview_cache_key(7, "hero", 2, "desktop", None, None);
        assert_eq!(base, "design:7:hero:2:desktop");
        let s1 = design_preview_cache_key(7, "hero", 2, "desktop", Some(1), None);
        assert_eq!(s1, base);
        let s2 = design_preview_cache_key(7, "hero", 2, "desktop", Some(2), None);
        assert_eq!(s2, "design:7:hero:2:desktop:s2");
        let tw = json!({"--accent": "#ff0000"});
        let with_tw = design_preview_cache_key(7, "hero", 2, "desktop", None, Some(&tw));
        assert!(with_tw.starts_with("design:7:hero:2:desktop:t"));
        assert_ne!(with_tw, base);
    }
}
