use rune::{El, Icon, col, el, row, text};
use rune_kit::Kit;

use crate::app_state::DesktopState;
use crate::ext_ui::slots::{
    arranged_composer_slot, extension_composer_items, has_custom_composer_layout,
    move_composer_slot, reset_composer_slots, set_slot_shown, slot_key_slug,
};
use crate::text_flow::TextFlow;
use crate::theme_kit::PocketTokens;
use crate::ui::icons;
use crate::ui::layout_slots::Group;
use crate::ui::sheets_settings::widgets::{sheet_button, sheet_toggle};

/// Lucide `chevron-up` vector glyph matching `icons::CHEVRON_DOWN` and `status_items.rs`.
pub(super) static CHEVRON_UP: Icon = Icon {
    name: "chevron-up",
    view: 24.0,
    body: r#"<path d="M18 15l-6-6-6 6" fill="none" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" stroke-linejoin="round"/>"#,
};

#[derive(Clone, Copy)]
pub(super) enum Section {
    Composer,
    Slot(Group),
}

#[derive(Hash)]
struct Entry {
    id: String,
    label: String,
    note: Option<String>,
    fixed: bool,
    hidden: bool,
}

impl Section {
    fn labels(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Composer => ("composer", "Message box buttons", "in the message box"),
            Self::Slot(Group::Topbar) => ("topbar", "Top bar buttons", "in the top bar"),
            Self::Slot(Group::Places) => ("places", "Places", "in Places"),
            Self::Slot(Group::Reply) => ("reply", "Under Pi’s answers", "under Pi’s answers"),
        }
    }

    fn entries(self, s: &DesktopState) -> Vec<Entry> {
        match self {
            Self::Composer => arranged_composer_slot(
                &s.app.composer_order,
                &s.app.composer_hidden,
                extension_composer_items(s),
            )
            .into_iter()
            .map(|e| Entry {
                id: e.item.id,
                label: e.item.label,
                note: e
                    .item
                    .ext_button
                    .filter(|ext| !ext.module.trim().is_empty())
                    .map(|ext| format!("From {}", ext.module)),
                fixed: e.item.fixed,
                hidden: e.hidden,
            })
            .collect(),
            Self::Slot(group) => group
                .arranged(s)
                .into_iter()
                .map(|item| Entry {
                    id: item.id.into(),
                    label: item.label.into(),
                    fixed: item.fixed,
                    hidden: !item.fixed && group.layout(s).hidden.contains(item.id),
                    note: item
                        .id
                        .strip_prefix("ext:")
                        .and_then(|id| id.split_once(':'))
                        .map(|(module, _)| format!("From {module}")),
                })
                .collect(),
        }
    }

    fn move_by(self, st: &mut DesktopState, id: &str, delta: isize) {
        match self {
            Self::Composer => {
                let ext = extension_composer_items(st);
                move_composer_slot(&mut st.app.composer_order, ext, id, delta);
            }
            Self::Slot(group) => group.move_by(st, id, delta),
        }
        st.save_prefs();
    }
}

pub(super) fn render(
    section: Section,
    s: &DesktopState,
    k: &Kit,
    t: &PocketTokens,
    chrome: u64,
) -> El {
    let entries = section.entries(s);
    let changed = match section {
        Section::Composer => {
            has_custom_composer_layout(&s.app.composer_order, &s.app.composer_hidden)
        }
        Section::Slot(group) => !group.layout(s).is_empty(),
    };
    let key = section.labels().0;
    rune::memo(
        format!("appearance-{key}-section"),
        (chrome, &entries, changed),
        || render_section(section, &entries, changed, k, t),
    )
}

fn render_section(
    section: Section,
    entries: &[Entry],
    changed: bool,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let (key, title, _) = section.labels();
    let movable_len = entries.iter().filter(|e| !e.fixed).count();
    let mut header = row()
        .key(format!("appearance-{key}-header"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .justify_between()
        .gap(8.0)
        .child(
            text(title.to_uppercase())
                .flow()
                .key(format!("appearance-{key}-heading"))
                .font(k.ty.ui_medium)
                .color(t.muted),
        );

    if changed {
        let reset_body = row()
            .key(format!("appearance-{key}-reset"))
            .min_w(24.0)
            .min_h(38.0)
            .px(10.0)
            .py(4.0)
            .items_center()
            .justify_center()
            .radius(t.r_control)
            .fill(t.card)
            .border(1.0, t.hair_strong)
            .hover_fill(k.c.hover)
            .child(text("Reset").font(k.ty.ui_medium).color(t.text));
        header = header.child(sheet_button(
            reset_body,
            format!("Reset {}", title.to_lowercase()),
            false,
            k,
            move |st: &mut DesktopState| {
                match section {
                    Section::Composer => reset_composer_slots(
                        &mut st.app.composer_order,
                        &mut st.app.composer_hidden,
                    ),
                    Section::Slot(group) => *group.layout_mut(st) = Default::default(),
                }
                st.save_prefs();
            },
        ));
    }

    let mut list = col().w_full().min_w(0.0).gap(12.0);
    let mut next = 0;
    for entry in entries {
        let pos = (!entry.fixed).then(|| {
            let pos = next;
            next += 1;
            pos
        });
        list = list.child(render_row(section, entry, pos, movable_len, k, t));
    }

    col()
        .key(format!("appearance-{key}-section"))
        .w_full()
        .min_w(0.0)
        .gap(12.0)
        .pt(16.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.hair)
        .child(header)
        .child(list)
}

fn render_row(
    section: Section,
    entry: &Entry,
    movable_pos: Option<usize>,
    movable_len: usize,
    k: &Kit,
    t: &PocketTokens,
) -> El {
    let (key, _, location) = section.labels();
    let id = entry.id.clone();
    let slug = slot_key_slug(&id);
    let label = entry.label.clone();
    let note = if entry.fixed {
        Some("Always shown".into())
    } else {
        entry.note.clone()
    };

    let mut text_col = col().grow(1.0).min_w(0.0).gap(4.0).child(
        text(label.clone())
            .font(k.ty.body_medium)
            .color(t.text)
            .flow(),
    );
    if let Some(note) = note {
        text_col = text_col.child(text(note).font(k.ty.ui).color(t.muted).flow());
    }

    let mut line = row()
        .key(format!("appearance-{key}-row-{slug}"))
        .w_full()
        .min_w(0.0)
        .px(14.0)
        .py(10.0)
        .gap(12.0)
        .items_center()
        .radius(t.r_card)
        .fill(t.card)
        .border(1.0, t.hair)
        .child(text_col);

    if let Some(pos) = movable_pos {
        let up_disabled = pos == 0;
        let down_disabled = pos + 1 >= movable_len;
        let shown = !entry.hidden;
        let fixed = entry.fixed;

        let id_up = id.clone();
        let up_btn = move_arrow_button(
            format!("appearance-{key}-up-{slug}"),
            format!("Move {label} earlier"),
            &CHEVRON_UP,
            up_disabled,
            k,
            t,
            move |st: &mut DesktopState| section.move_by(st, &id_up, -1),
        );
        let id_down = id.clone();
        let down_btn = move_arrow_button(
            format!("appearance-{key}-down-{slug}"),
            format!("Move {label} later"),
            &icons::CHEVRON_DOWN,
            down_disabled,
            k,
            t,
            move |st: &mut DesktopState| section.move_by(st, &id_down, 1),
        );
        let id_toggle = id;
        let switch = slot_switch(
            format!("appearance-{key}-toggle-{slug}"),
            format!("{label} {location}"),
            shown,
            k,
            t,
            move |st: &mut DesktopState| {
                let hidden = match section {
                    Section::Composer => &mut st.app.composer_hidden,
                    Section::Slot(group) => &mut group.layout_mut(st).hidden,
                };
                set_slot_shown(hidden, &id_toggle, fixed, !shown);
                st.save_prefs();
            },
        );

        line = line.child(
            row()
                .items_center()
                .gap(4.0)
                .child(up_btn)
                .child(down_btn)
                .child(switch),
        );
    }

    line
}

pub(super) fn move_arrow_button(
    key: String,
    label: String,
    icon: &'static Icon,
    disabled: bool,
    k: &Kit,
    t: &PocketTokens,
    on_press: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let mut body = row()
        .key(key)
        .size(36.0, 36.0)
        .center()
        .radius(t.r_control)
        .fill(t.well)
        .border(1.0, t.hair)
        .help(label.clone())
        .child(icons::svg(icon, 13.5, t.muted).a11y_hidden());
    if !disabled {
        body = body.hover_fill(k.c.hover);
    }
    sheet_button(body, label, disabled, k, on_press)
}

pub(super) fn slot_switch(
    key: String,
    label: String,
    on: bool,
    k: &Kit,
    t: &PocketTokens,
    on_toggle: impl Fn(&mut DesktopState) + 'static,
) -> El {
    let track = row()
        .w(36.0)
        .h(20.0)
        .px(2.0)
        .items_center()
        .justify_start()
        .radius(t.r_pill)
        .fill(if on { t.brand_fill } else { t.well })
        .border(1.0, if on { t.brand_fill } else { t.hair_strong })
        .child(if on { el().grow(1.0) } else { el() })
        .child(el().size(14.0, 14.0).radius(t.r_pill).fill(if on {
            t.brand_fill_ink
        } else {
            t.muted
        }));

    let hit = row()
        .key(key)
        .size(44.0, 40.0)
        .center()
        .radius(t.r_pill)
        .hover_fill(k.c.hover)
        .help(label.clone())
        .child(track.a11y_hidden());

    sheet_toggle(hit, label, None, on, k, on_toggle)
}
