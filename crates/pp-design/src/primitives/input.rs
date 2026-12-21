//! Input primitives: [`TextField`] (single-line), [`TextArea`] (multi-line), [`SearchField`],
//! and [`Keycap`].

use rune::{El, TextEdit, col, row, text};
use rune_kit::headless;

use crate::a11y::{
    MIN_HIT_TARGET, PRIMARY_CONTROL_HEIGHT, editor_text_style, ensure_hit_target_size,
    focus_ring_for_inset, join_description, resolve_accessible_name,
};
use crate::icons::IconId;
use crate::layout::TextFlow;
use crate::tokens::composite_over;

use super::button::{ButtonVariant, IconButton};
use super::{ControlSize, Ds};

/// 7. State-free single-line text field contract wrapping `rune_kit::headless::TextField`.
pub struct TextField<'a> {
    key: String,
    edit: &'a TextEdit,
    label: Option<String>,
    placeholder: String,
    description: Option<String>,
    error: Option<String>,
    invalid: bool,
    read_only: bool,
    required: bool,
    disabled: bool,
    secure: bool,
}

impl<'a> TextField<'a> {
    pub fn new(key: impl Into<String>, edit: &'a TextEdit) -> Self {
        Self {
            key: key.into(),
            edit,
            label: None,
            placeholder: String::new(),
            description: None,
            error: None,
            invalid: false,
            read_only: false,
            required: false,
            disabled: false,
            secure: false,
        }
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn error(mut self, error: impl Into<String>) -> Self {
        self.error = Some(error.into());
        self.invalid = true;
        self
    }

    pub fn invalid(mut self, invalid: bool) -> Self {
        self.invalid = invalid;
        self
    }

    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    pub fn required(mut self, required: bool) -> Self {
        self.required = required;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn secure(mut self, secure: bool) -> Self {
        self.secure = secure;
        self
    }

    pub fn build<S: 'static>(
        self,
        ds: Ds<'_>,
        lens: impl for<'b> Fn(&'b mut S) -> &'b mut TextEdit + 'static,
    ) -> El {
        let t = ds.tokens;
        let a11y_name = resolve_accessible_name(self.label.as_deref(), &self.placeholder);
        let desc = join_description(self.description.as_deref(), self.error.as_deref());
        let border_color = if self.invalid {
            t.status.err
        } else {
            t.border.control_ui
        };

        let input_key = format!("{}-input", self.key);
        let mut field = headless::TextField::input(self.edit, editor_text_style(ds.ty.ui))
            .key(input_key.clone())
            .placeholder(self.placeholder, t.ink.muted)
            .label(a11y_name)
            .invalid(self.invalid)
            .read_only(self.read_only)
            .required(self.required)
            .disabled(self.disabled)
            .secure(self.secure)
            .on_edit(lens);

        if let Some(d) = desc {
            field = field.description(d);
        }

        let editor = field
            .build()
            .no_focus_ring()
            .w_full()
            .min_w(0.0)
            .min_h(MIN_HIT_TARGET)
            .color(t.ink.text);
        let shell = ensure_hit_target_size(
            row()
                .key(format!("{}-box", self.key))
                .role("textbox")
                .w_full()
                .min_w(0.0)
                .items_center()
                .px(t.space.sx(10.0).max(8.0))
                .py(t.space.sy(6.0).max(4.0))
                .radius(t.radius.control)
                .fill(t.surface.field)
                .border(1.0, border_color)
                .child(editor),
            MIN_HIT_TARGET,
            PRIMARY_CONTROL_HEIGHT,
        );

        let shell = if self.disabled {
            shell.opacity(0.48)
        } else {
            focus_ring_for_inset(shell, input_key, t)
        };

        let mut stack = col()
            .key(self.key)
            .w_full()
            .min_w(0.0)
            .gap(t.space.sy(4.0).max(3.0));

        if let Some(lbl) = self.label {
            stack = stack.child(text(lbl).font(ds.ty.small_medium).color(t.ink.text));
        }
        stack = stack.child(shell);
        if let Some(err) = self.error {
            stack = stack.child(text(err).font(ds.ty.small).color(t.status.err).flow());
        } else if let Some(help) = self.description {
            stack = stack.child(text(help).font(ds.ty.small).color(t.ink.muted).flow());
        }
        stack
    }
}

/// 8. State-free multi-line text area contract.
pub struct TextArea<'a> {
    key: String,
    edit: &'a TextEdit,
    label: Option<String>,
    placeholder: String,
    description: Option<String>,
    error: Option<String>,
    min_h: f32,
    max_h: Option<f32>,
    return_inserts_newline: bool,
    read_only: bool,
    disabled: bool,
}

impl<'a> TextArea<'a> {
    pub fn new(key: impl Into<String>, edit: &'a TextEdit) -> Self {
        Self {
            key: key.into(),
            edit,
            label: None,
            placeholder: String::new(),
            description: None,
            error: None,
            min_h: 88.0,
            max_h: None,
            return_inserts_newline: true,
            read_only: false,
            disabled: false,
        }
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn error(mut self, error: impl Into<String>) -> Self {
        self.error = Some(error.into());
        self
    }

    pub fn min_height(mut self, h: f32) -> Self {
        self.min_h = h.max(PRIMARY_CONTROL_HEIGHT);
        self
    }

    pub fn max_height(mut self, h: f32) -> Self {
        self.max_h = Some(h.max(self.min_h));
        self
    }

    pub fn return_inserts_newline(mut self, yes: bool) -> Self {
        self.return_inserts_newline = yes;
        self
    }

    pub fn read_only(mut self, read_only: bool) -> Self {
        self.read_only = read_only;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn build<S: 'static>(
        self,
        ds: Ds<'_>,
        lens: impl for<'b> Fn(&'b mut S) -> &'b mut TextEdit + 'static,
    ) -> El {
        let t = ds.tokens;
        let is_invalid = self.error.is_some();
        let a11y_name = resolve_accessible_name(self.label.as_deref(), &self.placeholder);
        let desc = join_description(self.description.as_deref(), self.error.as_deref());
        let border_color = if is_invalid {
            t.status.err
        } else {
            t.border.control_ui
        };

        let input_key = format!("{}-input", self.key);
        let mut area = headless::TextField::area(self.edit, ds.ty.ui)
            .key(input_key.clone())
            .placeholder(self.placeholder, t.ink.muted)
            .label(a11y_name)
            .return_inserts_newline(self.return_inserts_newline)
            .invalid(is_invalid)
            .read_only(self.read_only)
            .disabled(self.disabled)
            .on_edit(lens);

        if let Some(d) = desc {
            area = area.description(d);
        }

        let editor = area
            .build()
            .no_focus_ring()
            .w_full()
            .min_w(0.0)
            .min_h(self.min_h.max(MIN_HIT_TARGET))
            .color(t.ink.text);
        let mut shell = col()
            .key(format!("{}-box", self.key))
            .role("textbox")
            .w_full()
            .min_w(0.0)
            .min_h(self.min_h)
            .px(t.space.sx(10.0).max(8.0))
            .py(t.space.sy(8.0).max(6.0))
            .radius(t.radius.control)
            .fill(t.surface.field)
            .border(1.0, border_color)
            .child(editor);

        if let Some(max_h) = self.max_h {
            shell = shell.max_h(max_h);
        }
        let shell = if self.disabled {
            shell.opacity(0.48)
        } else {
            focus_ring_for_inset(shell, input_key, t)
        };

        let mut stack = col()
            .key(self.key)
            .w_full()
            .min_w(0.0)
            .gap(t.space.sy(4.0).max(3.0));
        if let Some(lbl) = self.label {
            stack = stack.child(text(lbl).font(ds.ty.small_medium).color(t.ink.text));
        }
        stack = stack.child(shell);
        if let Some(err) = self.error {
            stack = stack.child(text(err).font(ds.ty.small).color(t.status.err).flow());
        } else if let Some(help) = self.description {
            stack = stack.child(text(help).font(ds.ty.small).color(t.ink.muted).flow());
        }
        stack
    }
}

/// 9. State-free search field (`IconId::Search` + single-line editor + optional clear button).
pub struct SearchField<'a> {
    key: String,
    edit: &'a TextEdit,
    placeholder: String,
    label: String,
    disabled: bool,
}

impl<'a> SearchField<'a> {
    pub fn new(key: impl Into<String>, edit: &'a TextEdit) -> Self {
        Self {
            key: key.into(),
            edit,
            placeholder: "Search…".into(),
            label: "Search".into(),
            disabled: false,
        }
    }

    pub fn placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn build<S: 'static>(
        self,
        ds: Ds<'_>,
        lens: impl for<'b> Fn(&'b mut S) -> &'b mut TextEdit + 'static,
        on_clear: Option<Box<dyn Fn(&mut S) + 'static>>,
    ) -> El {
        let t = ds.tokens;
        let has_query = !self.edit.text.is_empty();
        let input_key = format!("{}-input", self.key);
        let editor = headless::TextField::input(self.edit, editor_text_style(ds.ty.ui))
            .key(input_key.clone())
            .placeholder(self.placeholder, t.ink.muted)
            .label(self.label)
            .disabled(self.disabled)
            .on_edit(lens)
            .build()
            .no_focus_ring()
            .role("searchbox")
            .w_full()
            .min_w(0.0)
            .min_h(MIN_HIT_TARGET)
            .shrink()
            .color(t.ink.text);

        let mut bar = row()
            .key(self.key.clone())
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(t.space.sx(6.0).max(4.0))
            .px(t.space.sx(10.0).max(8.0))
            .py(t.space.sy(4.0).max(2.0))
            .radius(t.radius.control)
            .fill(t.surface.field)
            .border(1.0, composite_over(t.border.hair_2, t.surface.pane))
            .child(IconId::Search.render(14.0, t.ink.glyph))
            .child(editor);

        if has_query
            && !self.disabled
            && let Some(clear_cb) = on_clear
        {
            bar = bar.child(
                IconButton::new(format!("{}-clear", self.key), IconId::Close, "Clear search")
                    .variant(ButtonVariant::Ghost)
                    .size(ControlSize::Sm)
                    .build(ds, move |s: &mut S| clear_cb(s)),
            );
        }

        let bar = ensure_hit_target_size(bar, MIN_HIT_TARGET, PRIMARY_CONTROL_HEIGHT);
        if self.disabled {
            bar.opacity(0.48)
        } else {
            focus_ring_for_inset(bar, input_key, t)
        }
    }
}

/// 9b. State-free keyboard shortcut cap (`radius.tag`, monospace `ty.keycap`, subtle hairline).
pub struct Keycap {
    keys: String,
    a11y_label: Option<String>,
}

impl Keycap {
    pub fn new(keys: impl Into<String>) -> Self {
        Self {
            keys: keys.into(),
            a11y_label: None,
        }
    }

    pub fn aria_label(mut self, label: impl Into<String>) -> Self {
        self.a11y_label = Some(label.into());
        self
    }

    pub fn build(self, ds: Ds<'_>) -> El {
        let t = ds.tokens;
        let border = composite_over(t.border.hair_2, t.surface.pane);
        let mut cap = row()
            .items_center()
            .justify_center()
            .min_w(20.0)
            .px(5.0)
            .py(2.0)
            .radius(t.radius.tag)
            .fill(t.surface.card_2)
            .border(1.0, border)
            .child(text(self.keys).font(ds.ty.keycap).color(t.ink.muted));
        if let Some(lbl) = self.a11y_label {
            cap = cap.label(lbl);
        }
        cap
    }
}
