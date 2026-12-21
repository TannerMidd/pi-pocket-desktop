//! Icon registry, accessibility roving/naming helpers, and headless Rune Runtime primitive
//! contract + `a11y_audit` tests.

use std::collections::HashSet;

use pp_design::a11y::{
    MIN_HIT_TARGET, RovingAxis, RovingStep, join_description, mod_chord, normalize_accessible_name,
    reduced_motion_active, resolve_accessible_name, roving_key_step,
};
use pp_design::icons::{IconId, IconSize};
use pp_design::motion::{MAX_SETTLE_SECONDS, MotionPolicy, MotionPref};
use pp_design::primitives::{
    Availability, Badge, BadgeTone, Button, ButtonVariant, Card, CardTone, Checkbox, ContextMenu,
    ControlSize, Ds, EmptyState, IconButton, ListRow, MenuItem, ModalShell, Popover, SearchField,
    SegmentItem, SegmentedControl, Switch, TagChip, TextArea, TextField, Toast, ToastTone, Toggle,
    Well, WorkspaceShell, sheet_header,
};
use pp_design::tokens::{Density, ThemeSpec, resolve_theme};
use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime, TextEdit, col, row, text};

#[test]
fn icon_registry_lookup_names_and_sizes_are_complete_and_unique() {
    assert!(IconId::ALL.len() >= 55);
    let mut names = HashSet::new();
    for &id in IconId::ALL {
        let name = id.name();
        assert!(!name.is_empty());
        assert!(names.insert(name), "duplicate icon name: {name}");
        assert_eq!(IconId::from_name(name), Some(id));
        assert!(!id.accessible_name().is_empty());
        let glyph = id.glyph();
        assert_eq!(glyph.view, 24.0);
        assert!(glyph.body.contains("<path"));
    }
    assert_eq!(IconId::from_name("nonexistent-icon"), None);
    assert_eq!(IconSize::Xs.pt(), 12.0);
    assert_eq!(IconSize::Sm.pt(), 14.0);
    assert_eq!(IconSize::Md.pt(), 16.0);
    assert_eq!(IconSize::Lg.pt(), 20.0);
    assert_eq!(IconSize::Xl.pt(), 24.0);
    assert_eq!(IconSize::Custom(18.0).pt(), 18.0);
}

#[test]
fn a11y_roving_naming_and_reduced_motion_helpers() {
    let key = |k: Key| KeyEvent {
        key: k,
        mods: Mods::NONE,
    };
    let enabled = [true, false, true, true];

    // Skips disabled index 1 and wraps cleanly.
    assert_eq!(
        roving_key_step(
            &key(Key::Right),
            0,
            &enabled,
            RovingAxis::Horizontal,
            true,
            false
        ),
        RovingStep::Move(2)
    );
    assert_eq!(
        roving_key_step(
            &key(Key::Left),
            0,
            &enabled,
            RovingAxis::Horizontal,
            true,
            false
        ),
        RovingStep::Move(3)
    );
    assert_eq!(
        roving_key_step(
            &key(Key::Left),
            0,
            &enabled,
            RovingAxis::Horizontal,
            false,
            false
        ),
        RovingStep::Ignored
    );
    assert_eq!(
        roving_key_step(
            &key(Key::Down),
            0,
            &enabled,
            RovingAxis::Vertical,
            true,
            false
        ),
        RovingStep::Move(2)
    );
    assert_eq!(
        roving_key_step(
            &key(Key::End),
            0,
            &enabled,
            RovingAxis::Vertical,
            true,
            false
        ),
        RovingStep::Move(3)
    );
    assert_eq!(
        roving_key_step(
            &key(Key::Home),
            3,
            &enabled,
            RovingAxis::Vertical,
            true,
            false
        ),
        RovingStep::Move(0)
    );
    assert_eq!(
        roving_key_step(
            &key(Key::Enter),
            2,
            &enabled,
            RovingAxis::Vertical,
            true,
            false
        ),
        RovingStep::Activate(2)
    );
    assert_eq!(
        roving_key_step(
            &key(Key::Text(" ".into())),
            2,
            &enabled,
            RovingAxis::Vertical,
            true,
            true
        ),
        RovingStep::Activate(2)
    );
    assert_eq!(
        roving_key_step(
            &key(Key::Escape),
            2,
            &enabled,
            RovingAxis::Vertical,
            true,
            false
        ),
        RovingStep::Escape
    );
    // Modified keys are ignored by roving navigation.
    assert_eq!(
        roving_key_step(
            &KeyEvent {
                key: Key::Right,
                mods: Mods::SHIFT
            },
            0,
            &enabled,
            RovingAxis::Horizontal,
            true,
            false
        ),
        RovingStep::Ignored
    );

    assert_eq!(
        normalize_accessible_name("  Save  ").as_deref(),
        Some("Save")
    );
    assert_eq!(normalize_accessible_name("   "), None);
    assert_eq!(resolve_accessible_name(Some("  "), "Fallback"), "Fallback");
    assert_eq!(
        join_description(Some("Required"), Some("Too short")).as_deref(),
        Some("Too short. Required")
    );
    assert!(reduced_motion_active(MotionPolicy::reduced()));
    assert!(!reduced_motion_active(MotionPolicy::full()));
    assert!(mod_chord("K").ends_with('K'));
}

struct DemoState {
    spec: ThemeSpec,
    clicks: usize,
    toggled: bool,
    switched: bool,
    checked: bool,
    segment: usize,
    selected_row: usize,
    modal_open: bool,
    workspace_open: bool,
    popover_open: bool,
    menu_picked: Option<usize>,
    removed_tag: bool,
    dismissed_toast: bool,
    field: TextEdit,
    area: TextEdit,
    search: TextEdit,
}

impl DemoState {
    fn new(spec: ThemeSpec) -> Self {
        Self {
            spec,
            clicks: 0,
            toggled: false,
            switched: false,
            checked: false,
            segment: 0,
            selected_row: 0,
            modal_open: false,
            workspace_open: false,
            popover_open: false,
            menu_picked: None,
            removed_tag: false,
            dismissed_toast: false,
            field: TextEdit::new(""),
            area: TextEdit::new(""),
            search: TextEdit::new("rust"),
        }
    }
}

fn render_gallery(s: &DemoState, cx: &mut Cx<DemoState>) -> El {
    let resolved = resolve_theme(&s.spec);
    let ds = Ds::from_resolved(&resolved);
    let t = ds.tokens;
    cx.reduced_motion(t.motion.is_reduced());

    let mut overlay_layer: Vec<El> = Vec::new();

    let popover_trigger = Button::new("pop-trigger", "Open popover")
        .variant(ButtonVariant::Secondary)
        .size(ControlSize::Sm)
        .build(ds, |st: &mut DemoState| st.popover_open = !st.popover_open);

    let popover = Popover::new("demo-popover", "Quick actions", s.popover_open).build(
        ds,
        popover_trigger,
        ContextMenu::new(
            "demo-menu",
            "Row actions",
            vec![
                MenuItem::new("copy", "Copy link")
                    .icon(IconId::Copy)
                    .shortcut("⌘C"),
                MenuItem::new("disabled", "Locked").disabled(true),
                MenuItem::new("delete", "Delete")
                    .icon(IconId::Trash)
                    .danger(true),
            ],
        )
        .build(ds, |st: &mut DemoState, idx| {
            st.menu_picked = Some(idx);
            st.popover_open = false;
        }),
        &mut overlay_layer,
        |st: &mut DemoState| st.popover_open = false,
    );

    let controls_row = row()
        .gap(8.0)
        .items_center()
        .child(
            Button::new("btn-primary", "Save")
                .primary()
                .icon(IconId::Check)
                .build(ds, |st: &mut DemoState| st.clicks += 1),
        )
        .child(
            Button::new("btn-danger", "Delete")
                .danger()
                .availability(Availability::Blocked("Requires owner role"))
                .build(ds, |st: &mut DemoState| st.clicks += 100),
        )
        .child(
            Button::new("btn-busy", "Saving")
                .availability(Availability::Busy)
                .build(ds, |st: &mut DemoState| st.clicks += 100),
        )
        .child(
            IconButton::new("btn-icon", IconId::Settings, "Open settings")
                .size(ControlSize::Sm)
                .build(ds, |st: &mut DemoState| st.modal_open = true),
        )
        .child(
            Toggle::new("btn-toggle", "Pin", s.toggled)
                .icon(IconId::Pin)
                .size(ControlSize::Sm)
                .build(ds, |st: &mut DemoState| st.toggled = !st.toggled),
        )
        .child(
            Switch::new("sw-live", "Live preview", s.switched)
                .show_label(true)
                .build(ds, |st: &mut DemoState| st.switched = !st.switched),
        )
        .child(
            Checkbox::new("chk-agree", "Include logs", s.checked)
                .build(ds, |st: &mut DemoState| st.checked = !st.checked),
        )
        .child(popover);

    let segments = SegmentedControl::new(
        "seg-width",
        "Column width",
        vec![
            SegmentItem::new("comfy", "Comfortable"),
            SegmentItem::new("wide", "Wide"),
            SegmentItem::new("full", "Full"),
        ],
        s.segment,
    )
    .build(ds, |st: &mut DemoState, idx| st.segment = idx);

    let inputs = col()
        .w(420.0)
        .gap(8.0)
        .child(
            TextField::new("tf-name", &s.field)
                .label("Project name")
                .placeholder("pi-pocket")
                .description("Shown in the workspace header")
                .build(ds, |st: &mut DemoState| &mut st.field),
        )
        .child(
            TextArea::new("ta-notes", &s.area)
                .label("Notes")
                .placeholder("Add instructions…")
                .min_height(64.0)
                .build(ds, |st: &mut DemoState| &mut st.area),
        )
        .child(
            SearchField::new("sf-query", &s.search)
                .placeholder("Filter sessions")
                .build(
                    ds,
                    |st: &mut DemoState| &mut st.search,
                    Some(Box::new(|st: &mut DemoState| st.search = TextEdit::new(""))),
                ),
        );

    let surfaces = row()
        .w_full()
        .gap(12.0)
        .child(
            col().grow(1.0).min_w(0.0).child(
                Card::new().key("card-flat").tone(CardTone::Flat).build(
                    ds,
                    col()
                        .gap(6.0)
                        .child(
                            row()
                                .gap(6.0)
                                .child(Badge::new("Ready").tone(BadgeTone::Ok).build(ds))
                                .child(
                                    Badge::new("3")
                                        .tone(BadgeTone::Accent)
                                        .solid(true)
                                        .build(ds),
                                )
                                .child(
                                    TagChip::new("chip-rust", "rust")
                                        .icon(IconId::Tag)
                                        .accent(true)
                                        .build_removable(ds, |st: &mut DemoState| {
                                            st.removed_tag = true;
                                        }),
                                ),
                        )
                        .child(Well::new().key("well-code").title("main.rs").build(
                            ds,
                            text("fn main() {}").font(ds.ty.metadata).color(t.ink.body),
                        )),
                ),
            ),
        )
        .child(
            col().grow(1.0).min_w(0.0).child(
                Card::new().key("card-raised").tone(CardTone::Raised).build(
                    ds,
                    col()
                        .gap(4.0)
                        .child(
                            ListRow::new("row-0", "Design tokens")
                                .subtitle("Pocket & Lantern")
                                .icon(IconId::Palette)
                                .selected(s.selected_row == 0)
                                .current_page(s.selected_row == 0)
                                .build(ds, |st: &mut DemoState| st.selected_row = 0),
                        )
                        .child(
                            ListRow::new("row-1", "Motion policy")
                                .subtitle("Springs & curves")
                                .icon(IconId::Pulse)
                                .selected(s.selected_row == 1)
                                .build(ds, |st: &mut DemoState| st.selected_row = 1),
                        ),
                ),
            ),
        );

    let empty = EmptyState::new(
        IconId::Search,
        "No matching sessions",
        "Try clearing the search query or switching workspace filters.",
    )
    .key("empty-demo")
    .build(ds);

    let toast = Toast::new("toast-demo", "Theme saved")
        .detail("Pocket neutral applied")
        .tone(ToastTone::Ok)
        .build_dismissible(ds, |st: &mut DemoState| st.dismissed_toast = true);

    let mut page = col()
        .key("gallery-root")
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(12.0)
        .fill(t.surface.pane)
        .child(controls_row)
        .child(segments)
        .child(inputs)
        .child(surfaces)
        .child(empty)
        .child(toast);

    if s.modal_open {
        let content = col()
            .w_full()
            .child(sheet_header(
                "demo-modal",
                Some(IconId::Settings),
                "Preferences",
                Some("Design system modal"),
                ds,
                |st: &mut DemoState| st.modal_open = false,
            ))
            .child(
                col()
                    .padding(20.0)
                    .child(text("Modal body").font(ds.ty.ui).color(t.ink.body)),
            );
        overlay_layer.push(ModalShell::new("demo-modal", "Preferences").build(
            ds,
            content,
            |st: &mut DemoState| st.modal_open = false,
        ));
    }

    if s.workspace_open {
        let content = col().w_full().child(sheet_header(
            "demo-ws",
            Some(IconId::Sliders),
            "Workspace",
            None,
            ds,
            |st: &mut DemoState| st.workspace_open = false,
        ));
        overlay_layer.push(
            WorkspaceShell::new("demo-ws", "Workspace", (1280.0, 900.0))
                .top_inset(28.0)
                .build(ds, content, |st: &mut DemoState| st.workspace_open = false),
        );
    }

    for layer_el in overlay_layer {
        page = page.child(layer_el);
    }
    page
}

#[test]
fn all_primitives_pass_a11y_audit_and_min_hit_target_across_looks_and_tight_density() {
    let specs = [
        ThemeSpec::pocket_dark(),
        ThemeSpec::pocket_light(),
        ThemeSpec::lantern(),
        ThemeSpec::pocket_dark().with_density(Density::Tight),
    ];

    for spec in specs {
        let mut rt = Runtime::new(
            DemoState::new(spec.clone()),
            render_gallery,
            (1280.0, 960.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt.frame(0.5);

        let issues = rt.a11y_audit();
        assert!(
            issues.is_empty(),
            "expected 0 a11y_audit issues for {:?}/{:?}, got: {issues:?}",
            spec.look,
            spec.density
        );

        // Verify every interactive keyed control meets >= 24×24pt target floor.
        for key in [
            "btn-primary",
            "btn-danger",
            "btn-busy",
            "btn-icon",
            "btn-toggle",
            "sw-live",
            "chk-agree",
            "seg-width-seg-comfy",
            "seg-width-seg-wide",
            "seg-width-seg-full",
            "tf-name-box",
            "sf-query",
            "sf-query-clear",
            "chip-rust-remove",
            "row-0",
            "row-1",
            "toast-demo-dismiss",
        ] {
            let info = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .unwrap_or_else(|| panic!("missing element `{key}`"));
            assert!(
                info.rect[2] >= MIN_HIT_TARGET - 0.1 && info.rect[3] >= MIN_HIT_TARGET - 0.1,
                "{key} violated 24pt min target under {:?}: rect={:?}",
                spec.density,
                info.rect
            );
        }
    }
}

#[test]
fn modal_shell_is_opaque_from_frame_zero_and_settles_with_zero_idle_wakes() {
    for (pref, system_reduced, instant) in [
        (MotionPref::Full, false, false),
        (MotionPref::Fluid, false, false),
        (MotionPref::Reduced, false, true),
        (MotionPref::Auto, true, true),
    ] {
        let spec = ThemeSpec::pocket_dark().with_motion(pref, system_reduced);
        let mut rt = Runtime::new(
            DemoState::new(spec),
            render_gallery,
            (1280.0, 900.0),
            Env::new(true, 1.0),
        );
        rt.set_system_reduced_motion(system_reduced);
        rt.frame(0.0);
        rt.frame(0.7);

        rt.update(|st, tx| {
            st.modal_open = true;
            tx.animated();
        });
        rt.frame(0.0);

        let panel_opacity = rt.presented("demo-modal-panel").expect("modal panel").1;
        assert_eq!(
            panel_opacity, 1.0,
            "{pref:?}: panel must stay opaque from frame 0"
        );
        let scrim_opacity = rt.presented("demo-modal-scrim").expect("modal scrim").1;
        assert_eq!(
            scrim_opacity > 0.99,
            instant,
            "{pref:?}: scrim={scrim_opacity}"
        );

        // Step 60Hz frames up to MAX_SETTLE_SECONDS (0.65s) + 1 settle tick.
        for _ in 0..40 {
            rt.frame(MAX_SETTLE_SECONDS / 40.0);
        }
        rt.frame(0.05);
        assert!(
            !rt.animating(),
            "{pref:?}: modal must settle, still moving: {:?}",
            rt.elements()
                .iter()
                .filter(|e| e.moving)
                .map(|e| &e.key)
                .collect::<Vec<_>>()
        );
        assert_eq!(rt.next_wake(), None, "{pref:?}: zero idle wakes at rest");
    }
}

#[test]
fn workspace_shell_resolves_viewport_bounds_with_safe_top_inset() {
    let full = WorkspaceShell::new("ws", "Settings", (1440.0, 960.0)).top_inset(28.0);
    assert_eq!(full.resolved_size(), (1040.0, 820.0));

    let narrow = WorkspaceShell::new("ws", "Settings", (800.0, 600.0)).top_inset(28.0);
    assert_eq!(narrow.resolved_size(), (752.0, 524.0));
}

#[test]
fn interactive_primitives_dispatch_state_free_callbacks_on_pointer_press() {
    let mut rt = Runtime::new(
        DemoState::new(ThemeSpec::pocket_dark().with_motion(MotionPref::Reduced, true)),
        render_gallery,
        (1280.0, 960.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);

    let click_key = |rt: &mut Runtime<DemoState>, key: &str| {
        let rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
            .unwrap_or_else(|| panic!("missing `{key}`"))
            .rect;
        let cx = rect[0] + rect[2] * 0.5;
        let cy = rect[1] + rect[3] * 0.5;
        rt.pointer_down(cx, cy);
        rt.pointer_up(cx, cy);
        rt.frame(0.0);
    };

    click_key(&mut rt, "btn-primary");
    click_key(&mut rt, "btn-danger"); // Blocked -> must NOT fire
    click_key(&mut rt, "btn-busy"); // Busy -> must NOT fire
    click_key(&mut rt, "btn-toggle");
    click_key(&mut rt, "sw-live");
    click_key(&mut rt, "chk-agree");
    click_key(&mut rt, "seg-width-seg-wide");
    click_key(&mut rt, "row-1");
    click_key(&mut rt, "chip-rust-remove");
    click_key(&mut rt, "toast-demo-dismiss");

    let st = &rt.state;
    assert_eq!(
        st.clicks, 1,
        "only enabled primary button may increment clicks"
    );
    assert!(st.toggled);
    assert!(st.switched);
    assert!(st.checked);
    assert_eq!(st.segment, 1);
    assert_eq!(st.selected_row, 1);
    assert!(st.removed_tag);
    assert!(st.dismissed_toast);
}
