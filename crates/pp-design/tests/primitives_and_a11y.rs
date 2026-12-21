//! Icon registry, accessibility roving/naming helpers, and headless Rune Runtime primitive
//! contract + `a11y_audit` tests.

use std::borrow::Cow;
use std::collections::HashSet;

use pp_design::a11y::{
    MIN_HIT_TARGET, RovingAxis, RovingStep, join_description, mod_chord, normalize_accessible_name,
    reduced_motion_active, resolve_accessible_name, roving_key_step,
};
use pp_design::icons::{IconId, IconSize};
use pp_design::motion::{MAX_SETTLE_SECONDS, MotionPolicy, MotionPref};
use pp_design::primitives::{
    Availability, Badge, BadgeTone, Banner, BannerTone, Button, ButtonVariant, Card, CardTone,
    Checkbox, ContextMenu, ControlSize, DIFF_SPLIT_MIN_WIDTH, DiffFileStatus, DiffFrame, DiffHunk,
    DiffLayoutMode, DiffLine, Ds, EmptyState, GroupedListIndex, IconButton, Keycap, ListRow,
    MenuItem, MetricTile, MetricTone, ModalShell, Popover, ProgressBar, ProgressTone,
    ResolvedDiffLayout, SearchField, SectionCard, SegmentItem, SegmentedControl, StatusDot,
    StickyGroupHeader, Switch, Table, TableAlign, TableColumn, TableRow, TagChip, TextArea,
    TextField, Toast, ToastTone, Toggle, VirtualEntry, VirtualList, Well, WorkspaceShell,
    sheet_footer, sheet_header, sheet_header_with_actions,
};
use pp_design::tokens::{
    Density, PaletteSpec, ThemeLook, ThemeMode, ThemeSpec, WCAG_AA_TEXT, composite_over,
    contrast_over, resolve_theme,
};
use rune::{
    Color, Cx, El, Env, Key, KeyEvent, Mods, PaintCommand, Runtime, SystemAccent, TextEdit, col,
    row, text,
};

#[test]
fn icon_registry_lookup_names_and_sizes_are_complete_and_unique() {
    assert!(IconId::ALL.len() >= 80);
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
    // Web ui.js icon aliases and newly synced 0.36.10 icons
    assert_eq!(IconId::from_name("chevron"), Some(IconId::ChevronRight));
    assert_eq!(IconId::from_name("down"), Some(IconId::ChevronDown));
    assert_eq!(IconId::from_name("up"), Some(IconId::Send));
    assert_eq!(IconId::from_name("play"), Some(IconId::Play));
    assert_eq!(IconId::from_name("pause"), Some(IconId::Pause));
    assert_eq!(IconId::from_name("undo"), Some(IconId::Undo));
    assert_eq!(IconId::from_name("collapse"), Some(IconId::Collapse));
    assert_eq!(IconId::from_name("wheel"), Some(IconId::Wheel));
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
                                    Badge::new("Remote")
                                        .icon(IconId::External)
                                        .tone(BadgeTone::Link)
                                        .build(ds),
                                )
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

struct DataSceneState {
    spec: ThemeSpec,
    group_open: bool,
    selected_table_row: Option<usize>,
    diff_width: f32,
}

fn render_data_and_virtual_scene(s: &DataSceneState, cx: &mut Cx<DataSceneState>) -> El {
    let resolved = resolve_theme(&s.spec);
    let ds = Ds::from_resolved(&resolved);
    let t = ds.tokens;
    cx.reduced_motion(t.motion.is_reduced());

    let grouped = GroupedListIndex::from_groups([(400, s.group_open), (400, true)]);
    let sticky_indices = grouped.sticky_header_indices().to_vec();
    let total_entries = grouped.len();
    let grouped_for_key = grouped.clone();
    let grouped_for_row = grouped;
    let group_open = s.group_open;
    let spec_clone = s.spec.clone();

    let vlist = VirtualList::new("vlist-sessions", "Sessions", total_entries, 34.0)
        .height(220.0)
        .version(if group_open { 1 } else { 2 })
        .overscan(0.5, 0.25)
        .sticky_headers(sticky_indices)
        .build(
            ds,
            move |_st: &DataSceneState, idx| match grouped_for_key.get(idx) {
                Some(VirtualEntry::Header { group }) => Cow::Owned(format!("hdr-{group}")),
                Some(VirtualEntry::Item { group, item }) => {
                    Cow::Owned(format!("item-{group}-{item}"))
                }
                None => Cow::Borrowed("missing"),
            },
            move |_st: &DataSceneState, idx| {
                let res = resolve_theme(&spec_clone);
                let row_ds = Ds::from_resolved(&res);
                match grouped_for_row.get(idx) {
                    Some(VirtualEntry::Header { group: 0 }) => {
                        StickyGroupHeader::new("hdr-0", "Needs you")
                            .count(400)
                            .attention(true)
                            .build_collapsible(row_ds, group_open, |st: &mut DataSceneState| {
                                st.group_open = !st.group_open;
                            })
                    }
                    Some(VirtualEntry::Header { group }) => {
                        StickyGroupHeader::new(format!("hdr-{group}"), "Recent")
                            .count(400)
                            .build(row_ds)
                    }
                    Some(VirtualEntry::Item { group, item }) => ListRow::new(
                        format!("item-{group}-{item}"),
                        format!("Session {group}.{item}"),
                    )
                    .subtitle("main")
                    .icon(IconId::Chat)
                    .build(row_ds, |_: &mut DataSceneState| {}),
                    None => el_empty(),
                }
            },
        );

    let table = Table::new(
        "tbl-models",
        "Available models",
        vec![
            TableColumn::new("model", "Model").min_width(140.0),
            TableColumn::new("ctx", "Context")
                .align(TableAlign::Right)
                .width(100.0)
                .mono(true),
            TableColumn::new("cost", "Cost")
                .align(TableAlign::Right)
                .width(100.0)
                .mono(true)
                .sort(Some(true)),
        ],
        vec![
            TableRow::new("r0", ["Claude Sonnet", "200k", "$3.00"])
                .selected(s.selected_table_row == Some(0)),
            TableRow::new("r1", ["Gemini Pro", "1M", "$1.25"])
                .selected(s.selected_table_row == Some(1)),
        ],
    )
    .build_selectable(ds, |st: &mut DataSceneState, idx| {
        st.selected_table_row = Some(idx);
    });

    let metrics = row()
        .w_full()
        .gap(10.0)
        .child(
            col().grow(1.0).min_w(0.0).child(
                MetricTile::new("Frame p99", "6.2 ms")
                    .key("metric-p99")
                    .delta("-18%", MetricTone::Ok)
                    .caption("120Hz budget: 8.33 ms")
                    .icon(IconId::Gauge)
                    .build(ds),
            ),
        )
        .child(
            col().grow(1.0).min_w(0.0).child(
                MetricTile::new("Context", "42%")
                    .key("metric-ctx")
                    .tone(MetricTone::Accent)
                    .icon(IconId::Cpu)
                    .build(ds),
            ),
        );

    let progress = col()
        .w_full()
        .gap(8.0)
        .child(
            ProgressBar::determinate("Indexing workspace", 0.68)
                .key("pb-index")
                .tone(ProgressTone::Ok)
                .show_header(true)
                .build(ds),
        )
        .child(
            ProgressBar::indeterminate("Syncing relay")
                .key("pb-sync")
                .tone(ProgressTone::Warn)
                .build(ds),
        );

    let diff = DiffFrame::new(
        "diff-lib",
        "crates/pp-design/src/lib.rs",
        vec![DiffHunk::new(
            "@@ -10,4 +10,5 @@",
            vec![
                DiffLine::context(10, 10, "pub mod motion;"),
                DiffLine::removed(11, "pub mod old_widgets;"),
                DiffLine::added(11, "pub mod primitives;"),
                DiffLine::added(12, "pub mod typography;"),
                DiffLine::context(12, 13, "pub mod tokens;"),
            ],
        )],
    )
    .status(DiffFileStatus::Modified)
    .layout(DiffLayoutMode::Auto, s.diff_width)
    .build(ds);

    let extras = row()
        .items_center()
        .gap(8.0)
        .child(Keycap::new("⌘K").aria_label("Command K").build(ds))
        .child(StatusDot::new(BadgeTone::Ok).label("Connected").build(ds))
        .child(
            Banner::new("Strict lead mode active")
                .key("banner-strict")
                .description("Delegation requires explicit tool approval.")
                .tone(BannerTone::Warn)
                .build(ds),
        );

    col()
        .key("data-root")
        .w_full()
        .h_full()
        .padding(16.0)
        .gap(12.0)
        .fill(t.surface.pane)
        .child(extras)
        .child(
            SectionCard::new("Telemetry")
                .key("sec-telemetry")
                .description("Live frame and context metrics")
                .build(ds, col().gap(8.0).child(metrics).child(progress)),
        )
        .child(table)
        .child(diff)
        .child(vlist)
}

fn el_empty() -> El {
    rune::el()
}

#[test]
fn data_and_virtual_primitives_pass_a11y_virtualization_and_interaction_contracts() {
    assert_eq!(DIFF_SPLIT_MIN_WIDTH, 880.0);
    assert_eq!(
        DiffLayoutMode::Auto.resolve(879.0),
        ResolvedDiffLayout::Unified
    );
    assert_eq!(
        DiffLayoutMode::Auto.resolve(880.0),
        ResolvedDiffLayout::Split
    );

    let grouped = GroupedListIndex::from_groups([(3, true), (5, false), (2, true)]);
    assert_eq!(grouped.len(), 1 + 3 + 1 + 1 + 2);
    assert_eq!(grouped.sticky_header_indices(), &[0, 4, 5]);
    assert_eq!(grouped.get(0), Some(VirtualEntry::Header { group: 0 }));
    assert_eq!(
        grouped.get(3),
        Some(VirtualEntry::Item { group: 0, item: 2 })
    );
    assert_eq!(grouped.get(4), Some(VirtualEntry::Header { group: 1 }));
    assert_eq!(grouped.get(5), Some(VirtualEntry::Header { group: 2 }));

    for (spec, diff_w) in [
        (ThemeSpec::pocket_dark(), 720.0),
        (ThemeSpec::pocket_light(), 960.0),
        (ThemeSpec::lantern().with_density(Density::Tight), 960.0),
    ] {
        let mut rt = Runtime::new(
            DataSceneState {
                spec: spec.clone(),
                group_open: true,
                selected_table_row: None,
                diff_width: diff_w,
            },
            render_data_and_virtual_scene,
            (1080.0, 960.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt.frame(0.1);

        let issues = rt.a11y_audit();
        assert!(
            issues.is_empty(),
            "expected 0 a11y issues for {:?}/{:?}, got: {issues:?}",
            spec.look,
            spec.density
        );

        // VirtualList has 802 logical entries (2 headers + 800 rows) yet mounts O(viewport) rows.
        let mounted_items = rt
            .elements()
            .iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("item-")) && !e.exiting)
            .count();
        assert!(
            mounted_items > 0 && mounted_items < 40,
            "VirtualList must mount O(viewport) rows out of 800, mounted={mounted_items}"
        );

        // Verify >= 24pt target floors on collapsible sticky header and selectable table rows.
        for key in ["hdr-0", "tbl-models-row-r0", "tbl-models-row-r1"] {
            let info = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
                .unwrap_or_else(|| panic!("missing `{key}`"));
            assert!(
                info.rect[2] >= MIN_HIT_TARGET - 0.1 && info.rect[3] >= MIN_HIT_TARGET - 0.1,
                "{key} violated 24pt floor: rect={:?}",
                info.rect
            );
        }

        // Click selectable table row & collapsible sticky header.
        let row_rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("tbl-models-row-r1"))
            .unwrap()
            .rect;
        rt.pointer_down(row_rect[0] + 20.0, row_rect[1] + row_rect[3] * 0.5);
        rt.pointer_up(row_rect[0] + 20.0, row_rect[1] + row_rect[3] * 0.5);
        rt.frame(0.0);
        assert_eq!(rt.state.selected_table_row, Some(1));

        let hdr_rect = rt
            .elements()
            .into_iter()
            .find(|e| e.key.as_deref() == Some("hdr-0"))
            .unwrap()
            .rect;
        rt.pointer_down(hdr_rect[0] + 20.0, hdr_rect[1] + hdr_rect[3] * 0.5);
        rt.pointer_up(hdr_rect[0] + 20.0, hdr_rect[1] + hdr_rect[3] * 0.5);
        rt.frame(0.0);
        assert!(!rt.state.group_open);
    }
}

fn color_eq(a: Color, b: Color) -> bool {
    (a.r - b.r).abs() < 1e-3
        && (a.g - b.g).abs() < 1e-3
        && (a.b - b.b).abs() < 1e-3
        && (a.a - b.a).abs() < 1e-3
}

fn rect_approx_eq(a: [f32; 4], b: [f32; 4]) -> bool {
    (a[0] - b[0]).abs() < 2.0
        && (a[1] - b[1]).abs() < 2.0
        && (a[2] - b[2]).abs() < 2.0
        && (a[3] - b[3]).abs() < 2.0
}

fn send_key<S: 'static>(rt: &mut Runtime<S>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::NONE,
    });
    rt.frame(0.0);
}

fn focused_key<S: 'static>(rt: &Runtime<S>) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.focused && !e.exiting)
        .and_then(|e| e.key)
}

#[test]
fn editors_paint_visible_keyboard_focus_ring_without_default_ring_suppression() {
    struct EditorScene {
        spec: ThemeSpec,
        field: TextEdit,
        area: TextEdit,
        search: TextEdit,
    }

    fn view(s: &EditorScene, cx: &mut Cx<EditorScene>) -> El {
        let resolved = resolve_theme(&s.spec);
        let ds = Ds::from_resolved(&resolved);
        cx.reduced_motion(true);
        col()
            .w_full()
            .h_full()
            .padding(16.0)
            .gap(10.0)
            .fill(ds.tokens.surface.pane)
            .child(Button::new("ed-before", "Before").build(ds, |_: &mut EditorScene| {}))
            .child(
                TextField::new("tf-name", &s.field)
                    .label("Project")
                    .placeholder("pi-pocket")
                    .build(ds, |st: &mut EditorScene| &mut st.field),
            )
            .child(
                TextArea::new("ta-notes", &s.area)
                    .label("Notes")
                    .placeholder("Add details")
                    .min_height(64.0)
                    .build(ds, |st: &mut EditorScene| &mut st.area),
            )
            .child(
                SearchField::new("sf-query", &s.search)
                    .placeholder("Search")
                    .build(
                        ds,
                        |st: &mut EditorScene| &mut st.search,
                        Some(Box::new(|st: &mut EditorScene| {
                            st.search = TextEdit::new("");
                        })),
                    ),
            )
            .child(Button::new("ed-after", "After").build(ds, |_: &mut EditorScene| {}))
    }

    let pink = Color {
        r: 1.0,
        g: 0.0,
        b: 0.5,
        a: 1.0,
    };
    let default_ring = pink.alpha(0.5).premul(1.0);

    for spec in [
        ThemeSpec::pocket_dark(),
        ThemeSpec::pocket_light(),
        ThemeSpec::lantern(),
    ] {
        let expected_ring = resolve_theme(&spec).tokens.accent.focus_ring;
        let mut rt = Runtime::new(
            EditorScene {
                spec: spec.clone().with_motion(MotionPref::Reduced, true),
                field: TextEdit::new("alpha"),
                area: TextEdit::new("beta"),
                search: TextEdit::new("rust"),
            },
            view,
            (640.0, 540.0),
            Env::new(true, 1.0),
        );
        rt.set_tab_visits_controls(true);
        rt.set_system_reduced_motion(true);
        rt.set_system_accent(SystemAccent::new(pink, pink));
        rt.frame(0.0);

        // Expected keyboard Tab order and the element whose rect must carry the visible focus ring.
        let expected_stops = [
            ("ed-before", "ed-before"),
            ("tf-name-input", "tf-name-box"),
            ("ta-notes-input", "ta-notes-box"),
            ("sf-query-input", "sf-query"),
            ("sf-query-clear", "sf-query-clear"),
            ("ed-after", "ed-after"),
        ];

        for (expected_focus, expected_ring_owner) in expected_stops {
            rt.key(KeyEvent {
                key: Key::Tab,
                mods: Mods::NONE,
            });
            let snap = rt.frame_snapshot(0.0);
            let focused = focused_key(&rt);
            assert_eq!(
                focused.as_deref(),
                Some(expected_focus),
                "{:?}: expected Tab focus on `{expected_focus}`, got `{focused:?}`",
                spec.look
            );

            // Never draw Rune's default system pink ring (no double ring / fallback ring).
            assert!(
                !rt.instances.iter().any(|i| i.border == default_ring),
                "{:?}: `{expected_focus}` unexpectedly painted Rune default ring",
                spec.look
            );

            let els = rt.elements();
            let owner_rect = els
                .iter()
                .find(|e| e.key.as_deref() == Some(expected_ring_owner) && !e.exiting)
                .unwrap_or_else(|| panic!("missing ring owner `{expected_ring_owner}`"))
                .rect;

            let matching_outlines: Vec<_> = snap
                .snapshot
                .commands
                .iter()
                .filter_map(|cmd| match cmd {
                    PaintCommand::Outline {
                        element_index,
                        shape,
                        width,
                        offset,
                        color,
                        ..
                    } if color_eq(*color, expected_ring) => {
                        let owner_key = element_index
                            .and_then(|idx| els.get(idx))
                            .and_then(|e| e.key.as_deref())
                            .map(str::to_owned);
                        Some((owner_key, shape.rect, *width, *offset))
                    }
                    _ => None,
                })
                .collect();

            assert_eq!(
                matching_outlines.len(),
                1,
                "{:?}: expected exactly 1 visible focus ring for `{expected_focus}` on `{expected_ring_owner}`, got {matching_outlines:?}",
                spec.look
            );
            let (ring_owner_key, ring_rect, width, _offset) = &matching_outlines[0];
            assert_eq!(
                ring_owner_key.as_deref(),
                Some(expected_ring_owner),
                "{:?}: expected focus ring on `{expected_ring_owner}`, got `{ring_owner_key:?}`",
                spec.look
            );
            assert!(
                *width >= 1.9,
                "{:?}: expected >= 2pt focus ring width on `{expected_focus}`, got {width}",
                spec.look
            );
            assert!(
                rect_approx_eq(*ring_rect, owner_rect),
                "{:?}: ring rect {ring_rect:?} did not match owner `{expected_ring_owner}` rect {owner_rect:?}",
                spec.look
            );
        }
    }
}

#[test]
fn roving_focus_groups_and_overlays_handle_keyboard_navigation_disabled_and_focus_return() {
    struct RovingState {
        auto_seg: usize,
        manual_seg: usize,
        popover_open: bool,
        modal_open: bool,
        menu_picked: Vec<usize>,
        blocked_hits: usize,
        busy_hits: usize,
        disabled_hits: usize,
    }

    fn view(s: &RovingState, cx: &mut Cx<RovingState>) -> El {
        let resolved =
            resolve_theme(&ThemeSpec::pocket_dark().with_motion(MotionPref::Reduced, true));
        let ds = Ds::from_resolved(&resolved);
        cx.reduced_motion(true);

        let mut layers = Vec::new();

        let auto_seg = SegmentedControl::new(
            "auto-seg",
            "Auto mode",
            vec![
                SegmentItem::new("a", "Alpha"),
                SegmentItem::new("b", "Beta").disabled(true),
                SegmentItem::new("c", "Gamma"),
                SegmentItem::new("d", "Delta"),
            ],
            s.auto_seg,
        )
        .build(ds, |st: &mut RovingState, idx| st.auto_seg = idx);

        let manual_seg = SegmentedControl::new(
            "manual-seg",
            "Manual mode",
            vec![
                SegmentItem::new("x", "X"),
                SegmentItem::new("y", "Y").disabled(true),
                SegmentItem::new("z", "Z"),
            ],
            s.manual_seg,
        )
        .wrap(false)
        .manual_activation(true)
        .build(ds, |st: &mut RovingState, idx| st.manual_seg = idx);

        let menu_trigger = Button::new("menu-trigger", "Actions")
            .build(ds, |st: &mut RovingState| {
                st.popover_open = !st.popover_open
            });
        let menu = ContextMenu::new(
            "ctx-menu",
            "Row actions",
            vec![
                MenuItem::new("copy", "Copy"),
                MenuItem::new("locked", "Locked").disabled(true),
                MenuItem::new("delete", "Delete").danger(true),
            ],
        )
        .build_anchored(
            ds,
            menu_trigger,
            s.popover_open,
            &mut layers,
            |st: &mut RovingState, idx| {
                st.menu_picked.push(idx);
                st.popover_open = false;
            },
            |st: &mut RovingState| st.popover_open = false,
        );

        let modal_trigger = Button::new("modal-trigger", "Open modal")
            .build(ds, |st: &mut RovingState| st.modal_open = true);

        let avail_row = row()
            .gap(8.0)
            .child(
                Button::new("btn-dis", "Disabled")
                    .availability(Availability::Disabled)
                    .build(ds, |st: &mut RovingState| st.disabled_hits += 1),
            )
            .child(
                Button::new("btn-blk", "Blocked")
                    .availability(Availability::Blocked("Missing permission"))
                    .build(ds, |st: &mut RovingState| st.blocked_hits += 1),
            )
            .child(
                Button::new("btn-bsy", "Busy")
                    .availability(Availability::Busy)
                    .build(ds, |st: &mut RovingState| st.busy_hits += 1),
            );

        let mut page = col()
            .w_full()
            .h_full()
            .padding(16.0)
            .gap(10.0)
            .fill(ds.tokens.surface.pane)
            .child(Button::new("sentinel-start", "Start").build(ds, |_: &mut RovingState| {}))
            .child(auto_seg)
            .child(manual_seg)
            .child(menu)
            .child(modal_trigger)
            .child(avail_row);

        if s.modal_open {
            let body = col()
                .w_full()
                .padding(16.0)
                .gap(8.0)
                .child(sheet_header(
                    "dlg",
                    Some(IconId::Settings),
                    "Dialog",
                    None,
                    ds,
                    |st: &mut RovingState| st.modal_open = false,
                ))
                .child(
                    Button::new("dlg-ok", "Done").build(ds, |st: &mut RovingState| {
                        st.modal_open = false;
                    }),
                );
            layers.push(ModalShell::new("dlg", "Dialog").build(
                ds,
                body,
                |st: &mut RovingState| {
                    st.modal_open = false;
                },
            ));
        }

        for layer in layers {
            page = page.child(layer);
        }
        page
    }

    let mut rt = Runtime::new(
        RovingState {
            auto_seg: 0,
            manual_seg: 0,
            popover_open: false,
            modal_open: false,
            menu_picked: Vec::new(),
            blocked_hits: 0,
            busy_hits: 0,
            disabled_hits: 0,
        },
        view,
        (960.0, 640.0),
        Env::new(true, 1.0),
    );
    rt.set_tab_visits_controls(true);
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);

    // 1. Tab enters sentinel-start, then enters auto-seg at its selected item `a` (single Tab stop).
    send_key(&mut rt, Key::Tab);
    assert_eq!(focused_key(&rt).as_deref(), Some("sentinel-start"));

    send_key(&mut rt, Key::Tab);
    assert_eq!(focused_key(&rt).as_deref(), Some("auto-seg-seg-a"));
    assert_eq!(rt.state.auto_seg, 0);

    // Right skips disabled `b`, lands on `c`, and follows selection.
    send_key(&mut rt, Key::Right);
    assert_eq!(focused_key(&rt).as_deref(), Some("auto-seg-seg-c"));
    assert_eq!(rt.state.auto_seg, 2);

    // End jumps to last enabled item `d` and selects it.
    send_key(&mut rt, Key::End);
    assert_eq!(focused_key(&rt).as_deref(), Some("auto-seg-seg-d"));
    assert_eq!(rt.state.auto_seg, 3);

    // Right at end wraps to `a`.
    send_key(&mut rt, Key::Right);
    assert_eq!(focused_key(&rt).as_deref(), Some("auto-seg-seg-a"));
    assert_eq!(rt.state.auto_seg, 0);

    // Left at start wraps to `d`.
    send_key(&mut rt, Key::Left);
    assert_eq!(focused_key(&rt).as_deref(), Some("auto-seg-seg-d"));
    assert_eq!(rt.state.auto_seg, 3);

    // Home jumps to `a`.
    send_key(&mut rt, Key::Home);
    assert_eq!(focused_key(&rt).as_deref(), Some("auto-seg-seg-a"));
    assert_eq!(rt.state.auto_seg, 0);

    // 2. Single Tab exits auto-seg directly into manual-seg's selected item `x`.
    send_key(&mut rt, Key::Tab);
    assert_eq!(focused_key(&rt).as_deref(), Some("manual-seg-seg-x"));

    // wrap(false): Left at start stays on `x`.
    send_key(&mut rt, Key::Left);
    assert_eq!(focused_key(&rt).as_deref(), Some("manual-seg-seg-x"));
    assert_eq!(rt.state.manual_seg, 0);

    // manual_activation(true): Right skips disabled `y` and focuses `z` WITHOUT changing selection.
    send_key(&mut rt, Key::Right);
    assert_eq!(focused_key(&rt).as_deref(), Some("manual-seg-seg-z"));
    assert_eq!(rt.state.manual_seg, 0);

    // Enter activates focused item `z`.
    send_key(&mut rt, Key::Enter);
    assert_eq!(rt.state.manual_seg, 2);

    // 3. Single Tab exits manual-seg to menu-trigger; Enter opens ContextMenu popover.
    send_key(&mut rt, Key::Tab);
    assert_eq!(focused_key(&rt).as_deref(), Some("menu-trigger"));
    send_key(&mut rt, Key::Enter);
    assert!(rt.state.popover_open);

    // Move focus into the menu's first item, then rove vertically skipping disabled `locked`.
    if focused_key(&rt).as_deref() != Some("ctx-menu-item-copy") {
        send_key(&mut rt, Key::Tab);
    }
    assert_eq!(focused_key(&rt).as_deref(), Some("ctx-menu-item-copy"));
    assert!(rt.state.menu_picked.is_empty());

    // Down skips disabled `locked` -> focuses `delete` WITHOUT triggering selection (manual menu).
    send_key(&mut rt, Key::Down);
    assert_eq!(focused_key(&rt).as_deref(), Some("ctx-menu-item-delete"));
    assert!(rt.state.menu_picked.is_empty());

    // Down at end wraps to `copy`; Up wraps back to `delete`.
    send_key(&mut rt, Key::Down);
    assert_eq!(focused_key(&rt).as_deref(), Some("ctx-menu-item-copy"));
    send_key(&mut rt, Key::Up);
    assert_eq!(focused_key(&rt).as_deref(), Some("ctx-menu-item-delete"));

    // Home / End move to first / last enabled menu item without activating.
    send_key(&mut rt, Key::Home);
    assert_eq!(focused_key(&rt).as_deref(), Some("ctx-menu-item-copy"));
    send_key(&mut rt, Key::End);
    assert_eq!(focused_key(&rt).as_deref(), Some("ctx-menu-item-delete"));
    assert!(rt.state.menu_picked.is_empty());

    // Space activates focused menu item (`delete`, index 2) and closes popover.
    send_key(&mut rt, Key::Text(" ".into()));
    assert_eq!(rt.state.menu_picked, vec![2]);
    assert!(!rt.state.popover_open);

    // Re-open popover via menu-trigger, then Escape closes and restores focus to menu-trigger.
    assert_eq!(focused_key(&rt).as_deref(), Some("menu-trigger"));
    send_key(&mut rt, Key::Enter);
    assert!(rt.state.popover_open);
    send_key(&mut rt, Key::Escape);
    assert!(!rt.state.popover_open);
    assert_eq!(focused_key(&rt).as_deref(), Some("menu-trigger"));

    // 4. Tab to modal-trigger, open ModalShell via Enter, Escape closes and returns focus to opener.
    send_key(&mut rt, Key::Tab);
    assert_eq!(focused_key(&rt).as_deref(), Some("modal-trigger"));
    send_key(&mut rt, Key::Enter);
    assert!(rt.state.modal_open);
    send_key(&mut rt, Key::Escape);
    assert!(!rt.state.modal_open);
    assert_eq!(focused_key(&rt).as_deref(), Some("modal-trigger"));

    // 5. Availability keyboard rules: Disabled is skipped; Blocked & Busy are focusable no-ops.
    send_key(&mut rt, Key::Tab);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("btn-blk"),
        "Disabled button must be skipped by Tab; Blocked button must remain keyboard-focusable"
    );
    send_key(&mut rt, Key::Enter);
    send_key(&mut rt, Key::Text(" ".into()));
    assert_eq!(rt.state.blocked_hits, 0);

    send_key(&mut rt, Key::Tab);
    assert_eq!(focused_key(&rt).as_deref(), Some("btn-bsy"));
    send_key(&mut rt, Key::Enter);
    send_key(&mut rt, Key::Text(" ".into()));
    assert_eq!(rt.state.busy_hits, 0);
    assert_eq!(rt.state.disabled_hits, 0);
}

#[test]
fn astra_parity_additions_meet_a11y_typography_virtual_pinning_and_fluid_exit_contracts() {
    use pp_design::a11y::editor_text_style;
    use rune::TextStyle;

    // 1. editor_text_style clamps short line heights to MIN_HIT_TARGET without mutating font size.
    let small_style = TextStyle::new(12.0, 400.0).lh(16.0);
    let bumped = editor_text_style(small_style);
    assert_eq!(bumped.size, 12.0);
    assert!(bumped.line_px() >= MIN_HIT_TARGET);
    let tall_style = TextStyle::new(20.0, 400.0).lh(30.0);
    assert_eq!(editor_text_style(tall_style).line_px(), 30.0);

    // 2. New icon registry entries resolve cleanly.
    assert_eq!(IconId::from_name("chevron-up"), Some(IconId::ChevronUp));
    assert_eq!(IconId::from_name("upload"), Some(IconId::Upload));

    // 3. Fluid modal layer unmounts within T_EXIT (0.16s) with zero spring tail and honors focus_return.
    #[derive(Default)]
    struct ParityState {
        toggled_tx: usize,
        option_tx: usize,
        danger_soft_hits: usize,
        modal_open: bool,
        pinned: usize,
    }

    fn view(s: &ParityState, cx: &mut Cx<ParityState>) -> El {
        let resolved =
            resolve_theme(&ThemeSpec::pocket_dark().with_motion(MotionPref::Fluid, false));
        let ds = Ds::from_resolved(&resolved);
        let t = ds.tokens;
        cx.reduced_motion(false);

        let soft_danger = Button::new("btn-danger-soft", "Remove")
            .danger_soft()
            .trailing_icon(IconId::ArrowUpRight)
            .tooltip("Remove item")
            .size(ControlSize::Sm)
            .build(ds, |st: &mut ParityState| st.danger_soft_hits += 1);

        let small_toggle = Toggle::new("tog-sm", "Pinned", true)
            .size(ControlSize::Sm)
            .aria_label("Pinned filter")
            .description("Show only pinned sessions")
            .tooltip("Toggle pinned")
            .inset_ring(true)
            .build_tx(ds, |st: &mut ParityState, _| st.toggled_tx += 1);

        // Decorative switch track & checkbox indicator must add zero extra focusable controls.
        let decorative_row = row()
            .key("decor-row")
            .gap(8.0)
            .items_center()
            .child(Switch::track_visual(t, true, false))
            .child(Switch::track_visual(t, false, true))
            .child(Checkbox::indicator_visual(t, true, false))
            .child(Checkbox::indicator_visual(t, false, true));

        let badge = Badge::new("Beta")
            .key("parity-badge")
            .icon(IconId::Sparkle)
            .tone(BadgeTone::Accent)
            .build(ds);

        let flush_card = Card::new()
            .key("parity-flush-card")
            .tone(CardTone::Raised)
            .flush()
            .radius(t.radius.sheet)
            .build(ds, row().key("flush-inner").child(badge));

        let well = Well::new()
            .key("parity-well")
            .flush(true)
            .radius(t.radius.row)
            .omission_footer(42, "lines")
            .build(
                ds,
                text("line 1\nline 2")
                    .font(ds.ty.metadata)
                    .color(t.ink.body),
            );

        // Pinned VirtualList with 300 rows where row #220 is pinned far outside the initial viewport.
        let pinned_list = VirtualList::new("pinned-listbox", "Models", 300, 36.0)
            .role("listbox")
            .height(140.0)
            .pinned_index(Some(s.pinned))
            .build_with_state(
                s,
                ds,
                |_: &ParityState, i| Cow::Owned(format!("opt-{i}")),
                |st: &ParityState, i| {
                    let res = resolve_theme(&ThemeSpec::pocket_dark());
                    let rds = Ds::from_resolved(&res);
                    let selected = i == st.pinned;
                    ListRow::new(format!("opt-{i}"), format!("Model #{i}"))
                        .subtitle("anthropic · 200k")
                        .listbox_option(true)
                        .selected(selected)
                        .tooltip(format!("model/{i}"))
                        .tab_index(if selected { 0 } else { -1 })
                        .build_tx(rds, |st: &mut ParityState, _| st.option_tx += 1)
                },
            );

        // Inline virtual list without an inner scroll wrapper.
        let inline_list = VirtualList::new("inline-diff", "Patch lines", 12, 24.0)
            .inline(true)
            .build(
                ds,
                |_: &ParityState, i| Cow::Owned(format!("il-{i}")),
                |_: &ParityState, i| {
                    let res = resolve_theme(&ThemeSpec::pocket_dark());
                    let rds = Ds::from_resolved(&res);
                    text(format!("+ line {i}"))
                        .key(format!("il-{i}"))
                        .font(rds.ty.metadata)
                        .color(rds.tokens.status.ok)
                },
            );

        let header = sheet_header_with_actions(
            "hdr",
            Some(IconId::Settings),
            "Settings",
            Some("Workspace preferences"),
            [Button::new("hdr-reset", "Reset")
                .ghost()
                .size(ControlSize::Sm)
                .build(ds, |_: &mut ParityState| {})],
            ds,
            |st: &mut ParityState| st.modal_open = false,
        );
        let footer = sheet_footer(ds).child(
            Button::new("ftr-done", "Done")
                .primary()
                .build(ds, |st: &mut ParityState| st.modal_open = false),
        );

        let mut root = col()
            .key("parity-root")
            .w_full()
            .h_full()
            .padding(12.0)
            .gap(8.0)
            .fill(t.surface.pane)
            .child(
                row()
                    .gap(8.0)
                    .items_center()
                    .child(soft_danger)
                    .child(small_toggle)
                    .child(decorative_row),
            )
            .child(flush_card)
            .child(well)
            .child(pinned_list)
            .child(
                col()
                    .key("inline-host-scroll")
                    .w_full()
                    .h(80.0)
                    .scroll(rune::ScrollSpec::default())
                    .child(inline_list),
            );

        if s.modal_open {
            root = root.child(
                ModalShell::new("parity-modal", "Settings")
                    .focus_return("btn-danger-soft")
                    .build(
                        ds,
                        col().child(header).child(footer),
                        |st: &mut ParityState| {
                            st.modal_open = false;
                        },
                    ),
            );
        }

        // Smoke-check new motion helpers compile and yield sane values.
        let _ = MotionPolicy::fluid().fold_growth();
        let _ = MotionPolicy::fluid().meter_anim();
        let _ = MotionPolicy::fluid().exit_tween();
        let _ = MotionPolicy::fluid().apply_loaded(rune::el().key("loaded-probe"));

        root
    }

    let mut rt = Runtime::new(
        ParityState {
            modal_open: true,
            pinned: 220,
            ..Default::default()
        },
        view,
        (720.0, 640.0),
        Env::new(true, 1.0),
    );
    rt.frame(0.0);
    rt.frame(0.30);

    let issues = rt.a11y_audit();
    assert!(
        issues.is_empty(),
        "a11y_audit failed on parity scene: {issues:?}"
    );

    // Close modal under Fluid motion and verify finite T_EXIT unmount + focus_return.
    rt.update(|s, tx| {
        s.modal_open = false;
        tx.animated();
    });
    rt.frame(0.0);
    rt.frame(0.08);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.exiting && e.key.as_deref() == Some("parity-modal-layer")),
        "Fluid modal layer should be mid-exit at 0.08s"
    );
    rt.frame(0.10);
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.exiting && e.key.as_deref() == Some("parity-modal-layer")),
        "Fluid modal layer must finish unmounting on the T_EXIT deadline without a spring tail"
    );

    let els = rt.elements();
    let find = |k: &str| {
        els.iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(k))
    };

    // Pinned option #220 is mounted with role="option" and aria-selected (not aria-checked),
    // while total mounted options stay bounded.
    let pinned_opt = find("opt-220").expect("pinned row #220 must stay mounted");
    assert_eq!(pinned_opt.role, "option");
    let a11y_tree: serde_json::Value =
        serde_json::from_str(&rt.accessibility_json().to_string()).expect("valid a11y json");
    fn find_a11y_node<'a>(node: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
        if node["key"].as_str() == Some(key) {
            return Some(node);
        }
        node["children"]
            .as_array()?
            .iter()
            .find_map(|c| find_a11y_node(c, key))
    }
    let opt_node = find_a11y_node(&a11y_tree, "opt-220").expect("a11y node for opt-220");
    let states: Vec<&str> = opt_node["states"]
        .as_array()
        .map(|arr| arr.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    assert!(
        states.contains(&"selected"),
        "listbox_option(true).selected(true) must expose aria-selected, got states={states:?}"
    );
    assert!(
        !states.contains(&"checked"),
        "listbox_option(true) must not expose aria-checked, got states={states:?}"
    );
    let mounted_opts = els
        .iter()
        .filter(|e| !e.exiting && e.key.as_deref().is_some_and(|k| k.starts_with("opt-")))
        .count();
    assert!(
        mounted_opts < 40,
        "pinned VirtualList should mount O(viewport) + 1 rows, got {mounted_opts}"
    );

    // Well omission footer renders with expected key.
    assert!(find("parity-well-more").is_some());
    assert!(find("parity-badge").is_some());

    // Decorative switch/checkbox indicators must not create extra switch/checkbox roles.
    assert!(
        !els.iter()
            .any(|e| !e.exiting && matches!(e.role, "switch" | "checkbox")),
        "decorative switch/checkbox indicators must be a11y_hidden"
    );

    // Small Toggle uses small_medium font (12pt), matching Button::size(ControlSize::Sm).
    assert!(
        els.iter().any(|e| {
            !e.exiting
                && e.text.as_deref() == Some("Pinned")
                && e.text_style
                    .as_ref()
                    .is_some_and(|st| (st.size - 12.0).abs() < 0.01)
        }),
        "Toggle with ControlSize::Sm must use small_medium (12pt) typography"
    );

    // Interactive callbacks dispatch cleanly.
    rt.click("btn-danger-soft");
    rt.click("tog-sm");
    rt.frame(0.05);
    assert_eq!(rt.state.danger_soft_hits, 1);
    assert_eq!(rt.state.toggled_tx, 1);
}

#[test]
fn danger_soft_rendered_rest_hover_press_contrast_meets_wcag_aa() {
    let mut custom_dark = ThemeSpec::pocket_dark();
    custom_dark
        .palette
        .apply_css_tokens([("--o-red", "#d2766b")]);
    let mut custom_light = ThemeSpec::pocket_light();
    custom_light
        .palette
        .apply_css_tokens([("--o-red", "#d2766b")]);
    let mut custom_lantern = ThemeSpec::lantern();
    custom_lantern
        .palette
        .apply_css_tokens([("--o-red", "#d2766b")]);
    let lantern_light = ThemeSpec {
        palette: PaletteSpec::pocket_neutral_light(),
        look: ThemeLook::Lantern,
        mode: ThemeMode::Light,
        system_is_light: true,
        ..ThemeSpec::lantern()
    };
    let mut custom_lantern_light = lantern_light.clone();
    custom_lantern_light
        .palette
        .apply_css_tokens([("--o-red", "#d2766b")]);

    let cases: Vec<(&str, ThemeSpec)> = vec![
        ("pocket-dark", ThemeSpec::pocket_dark()),
        ("pocket-light", ThemeSpec::pocket_light()),
        ("lantern-dark", ThemeSpec::lantern()),
        ("lantern-light", lantern_light),
        ("pocket-dark--o-red-d2766b", custom_dark),
        ("pocket-light--o-red-d2766b", custom_light),
        ("lantern-dark--o-red-d2766b", custom_lantern),
        ("lantern-light--o-red-d2766b", custom_lantern_light),
    ];

    struct ProbeState {
        spec: ThemeSpec,
        variant: ButtonVariant,
    }
    fn probe_view(s: &ProbeState, cx: &mut Cx<ProbeState>) -> El {
        cx.reduced_motion(true);
        let resolved = resolve_theme(&s.spec);
        let ds = Ds::from_resolved(&resolved);
        col()
            .key("root")
            .w_full()
            .h_full()
            .padding(24.0)
            .fill(ds.tokens.surface.pane)
            .child(
                Button::new("ds-probe", "Delete")
                    .variant(s.variant)
                    .icon(IconId::Trash)
                    .shortcut("Ctrl D")
                    .build(ds, |_: &mut ProbeState| {}),
            )
    }

    let variants = [
        ButtonVariant::DangerSoft,
        ButtonVariant::Primary,
        ButtonVariant::Secondary,
        ButtonVariant::Ghost,
        ButtonVariant::Danger,
    ];

    for (label, raw_spec) in cases {
        let spec = raw_spec.with_motion(MotionPref::Reduced, true);
        let pane = resolve_theme(&spec).tokens.surface.pane;

        for variant in variants {
            let mut rt = Runtime::new(
                ProbeState {
                    spec: spec.clone(),
                    variant,
                },
                probe_view,
                (360.0, 120.0),
                Env::new(true, 1.0),
            );
            rt.set_system_reduced_motion(true);

            let sample_state = |rt: &mut Runtime<ProbeState>, state_name: &str| -> (f32, f32) {
                let snap = rt.frame_snapshot(0.0);
                // Ghost has transparent rest fill so it may omit a Fill command at rest; fall back to transparent over pane.
                let fill = snap
                    .snapshot
                    .commands
                    .iter()
                    .find_map(|cmd| match cmd {
                        PaintCommand::Fill {
                            key: Some(k),
                            role: "surface",
                            color,
                            ..
                        } if k.as_ref() == "ds-probe" => Some(*color),
                        _ => None,
                    })
                    .unwrap_or_else(|| {
                        if variant == ButtonVariant::Ghost && state_name == "rest" {
                            Color::TRANSPARENT
                        } else {
                            panic!(
                                "{label}/{variant:?}/{state_name}: missing surface Fill for ds-probe"
                            )
                        }
                    });
                let text_ink = snap
                    .snapshot
                    .commands
                    .iter()
                    .find_map(|cmd| match cmd {
                        PaintCommand::Text(run) if run.display.as_ref() == "Delete" => {
                            Some(run.color)
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| {
                        panic!("{label}/{variant:?}/{state_name}: missing Text run for Delete")
                    });
                let shortcut_ink = snap
                    .snapshot
                    .commands
                    .iter()
                    .find_map(|cmd| match cmd {
                        PaintCommand::Text(run) if run.display.as_ref() == "Ctrl D" => {
                            Some(run.color)
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| {
                        panic!("{label}/{variant:?}/{state_name}: missing Text run for Ctrl D")
                    });

                let eff_fill = composite_over(fill, pane);
                let label_cr = contrast_over(text_ink, eff_fill);
                let shortcut_cr = contrast_over(shortcut_ink, eff_fill);
                assert!(
                    label_cr >= WCAG_AA_TEXT,
                    "{label}/{variant:?}/{state_name}: rendered label contrast {label_cr:.3} < {WCAG_AA_TEXT} (ink={text_ink:?}, fill={fill:?}, eff_fill={eff_fill:?})"
                );
                assert!(
                    shortcut_cr >= WCAG_AA_TEXT,
                    "{label}/{variant:?}/{state_name}: rendered shortcut contrast {shortcut_cr:.3} < {WCAG_AA_TEXT} (shortcut_ink={shortcut_ink:?}, fill={fill:?}, eff_fill={eff_fill:?})"
                );
                (label_cr, shortcut_cr)
            };

            // Rest state (pointer outside button)
            rt.pointer_move(2.0, 2.0);
            let (rest_label, rest_sc) = sample_state(&mut rt, "rest");

            let btn_rect = rt
                .elements()
                .into_iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some("ds-probe"))
                .expect("ds-probe element")
                .rect;
            let cx = btn_rect[0] + btn_rect[2] * 0.5;
            let cy = btn_rect[1] + btn_rect[3] * 0.5;

            // Hover state
            rt.pointer_move(cx, cy);
            let (hover_label, hover_sc) = sample_state(&mut rt, "hover");

            // Press state
            rt.pointer_down(cx, cy);
            let (press_label, press_sc) = sample_state(&mut rt, "press");
            rt.pointer_up(cx, cy);

            assert!(
                rest_label >= WCAG_AA_TEXT
                    && hover_label >= WCAG_AA_TEXT
                    && press_label >= WCAG_AA_TEXT
                    && rest_sc >= WCAG_AA_TEXT
                    && hover_sc >= WCAG_AA_TEXT
                    && press_sc >= WCAG_AA_TEXT,
                "{label}/{variant:?}: contrast ratios label=({rest_label:.2}, {hover_label:.2}, {press_label:.2}), shortcut=({rest_sc:.2}, {hover_sc:.2}, {press_sc:.2})"
            );
        }
    }
}

#[test]
fn virtual_list_pinned_slice_shift_preserves_revision_key_and_global_positions() {
    // Explicit sticky-header omission contract on VirtualList.
    let unpinned_with_sticky = VirtualList::new("vl-check", "Check", 300, 36.0)
        .sticky_headers([0, 100, 200])
        .pinned_index(None);
    assert!(!unpinned_with_sticky.has_active_pin());
    assert!(unpinned_with_sticky.sticky_headers_active());

    let pinned_with_sticky = VirtualList::new("vl-check", "Check", 300, 36.0)
        .sticky_headers([0, 100, 200])
        .pinned_index(Some(220));
    assert!(pinned_with_sticky.has_active_pin());
    assert!(!pinned_with_sticky.sticky_headers_active());

    let oob_pin_with_sticky = VirtualList::new("vl-check", "Check", 300, 36.0)
        .sticky_headers([0, 100, 200])
        .pinned_index(Some(300));
    assert!(!oob_pin_with_sticky.has_active_pin());
    assert!(oob_pin_with_sticky.sticky_headers_active());

    struct ShiftState {
        count: usize,
        pinned: usize,
        version: u64,
        scroll_to_key: Option<String>,
    }

    fn view(s: &ShiftState, cx: &mut Cx<ShiftState>) -> El {
        let resolved =
            resolve_theme(&ThemeSpec::pocket_dark().with_motion(MotionPref::Reduced, true));
        let ds = Ds::from_resolved(&resolved);
        cx.reduced_motion(true);

        let list = VirtualList::new("shift-listbox", "Catalog", s.count, 36.0)
            .role("listbox")
            .height(180.0)
            .version(s.version)
            .sticky_headers([0, 100, 200])
            .pinned_index(Some(s.pinned))
            .build_with_state(
                s,
                ds,
                |_: &ShiftState, i| Cow::Owned(format!("row-key-{i}")),
                |st: &ShiftState, i| {
                    let res = resolve_theme(&ThemeSpec::pocket_dark());
                    let rds = Ds::from_resolved(&res);
                    // Deliberately use a different internal key than `row_key` to verify
                    // `build_with_state` stamps `row_key(state, pinned)` onto the pinned element.
                    ListRow::new(format!("inner-ignored-{i}"), format!("Item #{i}"))
                        .listbox_option(true)
                        .selected(i == st.pinned)
                        .build(rds, |_: &mut ShiftState| {})
                },
            );

        col()
            .key("shift-root")
            .w_full()
            .h_full()
            .padding(12.0)
            .fill(ds.tokens.surface.pane)
            .child(list)
    }

    fn find_a11y<'a>(node: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
        if node["key"].as_str() == Some(key) {
            return Some(node);
        }
        node["children"]
            .as_array()?
            .iter()
            .find_map(|c| find_a11y(c, key))
    }

    let mut rt = Runtime::new(
        ShiftState {
            count: 300,
            pinned: 220,
            version: 42,
            scroll_to_key: None,
        },
        view,
        (600.0, 320.0),
        Env::new(true, 1.0),
    );
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);
    rt.frame(0.05);

    // 1. Initial state: 300 rows, pin at 220 (after slice start=221, len=79).
    //    `row-key-220` must be mounted with key from `row_key` (not `inner-ignored-220`).
    let els = rt.elements();
    assert!(
        els.iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("row-key-220")),
        "pinned element must carry row_key(state, 220)"
    );
    assert!(
        !els.iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("inner-ignored-220")),
        "pinned element key must come from row_key callback"
    );

    let tree_before: serde_json::Value =
        serde_json::from_str(&rt.accessibility_json().to_string()).expect("valid a11y json");
    let list_node = find_a11y(&tree_before, "shift-listbox-rows").expect("listbox container");
    assert_eq!(list_node["setSize"].as_u64(), Some(300));
    let before_group =
        find_a11y(&tree_before, "shift-listbox-before").expect("before slice container");
    assert_eq!(before_group["setSize"].as_u64(), Some(300));
    let after_group =
        find_a11y(&tree_before, "shift-listbox-after").expect("after slice container");
    assert_eq!(after_group["setSize"].as_u64(), Some(300));

    let row0 = find_a11y(&tree_before, "row-key-0").expect("before row 0");
    assert_eq!(row0["position"].as_u64(), Some(1));
    let pin220 = find_a11y(&tree_before, "row-key-220").expect("pinned row 220");
    assert_eq!(pin220["position"].as_u64(), Some(221));

    // Scroll to the pinned row so the `after` slice (starting at 221) mounts in viewport.
    rt.update(|_, tx| {
        tx.scroll_center("row-key-220");
    });
    rt.frame(0.0);
    rt.frame(0.05);

    let tree_scrolled: serde_json::Value =
        serde_json::from_str(&rt.accessibility_json().to_string()).expect("valid a11y json");
    let after_group_scrolled =
        find_a11y(&tree_scrolled, "shift-listbox-after").expect("after slice container");
    assert_eq!(after_group_scrolled["setSize"].as_u64(), Some(300));
    let after221 = find_a11y(&tree_scrolled, "row-key-221")
        .expect("after slice first row (221) must be mounted near pinned row 220");
    assert_eq!(
        after221["position"].as_u64(),
        Some(222),
        "after slice must preserve global position 222 instead of resetting to 1"
    );

    // 2. Shift 300 -> 301 rows and move pin 220 -> 221 while keeping producer `version` constant (42)!
    //    Notice `after.len` stays 79 (300 - 220 - 1 == 301 - 221 - 1 == 79), so `after`'s
    //    `virtual_rows_version` MUST include `start` (221 -> 222) to avoid reusing stale key `row-key-221`.
    rt.update(|s, tx| {
        s.count = 301;
        s.pinned = 221;
        s.scroll_to_key = Some("row-key-221".to_string());
        tx.scroll_center("row-key-221");
    });
    rt.frame(0.0);
    rt.frame(0.05);

    let els_after = rt.elements();
    let count_key_221 = els_after
        .iter()
        .filter(|e| !e.exiting && e.key.as_deref() == Some("row-key-221"))
        .count();
    assert_eq!(
        count_key_221, 1,
        "row-key-221 must appear exactly once (as pinned row, not duplicated in stale after slice)"
    );
    assert!(
        els_after
            .iter()
            .any(|e| !e.exiting && e.key.as_deref() == Some("row-key-222")),
        "after slice must advance to start=222 and mount row-key-222"
    );

    let tree_shifted: serde_json::Value =
        serde_json::from_str(&rt.accessibility_json().to_string()).expect("valid a11y json");
    let list_shifted = find_a11y(&tree_shifted, "shift-listbox-rows").expect("listbox container");
    assert_eq!(list_shifted["setSize"].as_u64(), Some(301));
    let before_shifted =
        find_a11y(&tree_shifted, "shift-listbox-before").expect("before slice container");
    assert_eq!(before_shifted["setSize"].as_u64(), Some(301));
    let after_shifted =
        find_a11y(&tree_shifted, "shift-listbox-after").expect("after slice container");
    assert_eq!(after_shifted["setSize"].as_u64(), Some(301));

    let pin221 = find_a11y(&tree_shifted, "row-key-221").expect("new pinned row 221");
    assert_eq!(pin221["position"].as_u64(), Some(222));

    let after222 = find_a11y(&tree_shifted, "row-key-222").expect("shifted after row 222");
    assert_eq!(
        after222["position"].as_u64(),
        Some(223),
        "shifted after slice first row must have global position 223 of 301"
    );

    // Scroll back to top and check before slice global positions against 301.
    rt.update(|_, tx| {
        tx.scroll_to("shift-listbox", 0.0, 0.0);
    });
    rt.frame(0.0);
    rt.frame(0.05);
    let tree_top: serde_json::Value =
        serde_json::from_str(&rt.accessibility_json().to_string()).expect("valid a11y json");
    let top_before = find_a11y(&tree_top, "shift-listbox-before").expect("before slice at top");
    assert_eq!(top_before["setSize"].as_u64(), Some(301));
    let top0 = find_a11y(&tree_top, "row-key-0").expect("before row 0 at top");
    assert_eq!(top0["position"].as_u64(), Some(1));
}

#[test]
fn modal_and_workspace_shells_honor_explicit_focus_return() {
    #[derive(Default)]
    struct ShellState {
        modal_open: bool,
        workspace_open: bool,
    }

    fn view(s: &ShellState, cx: &mut Cx<ShellState>) -> El {
        let resolved =
            resolve_theme(&ThemeSpec::pocket_dark().with_motion(MotionPref::Reduced, true));
        let ds = Ds::from_resolved(&resolved);
        cx.reduced_motion(true);

        let mut root = col()
            .key("shell-root")
            .w_full()
            .h_full()
            .padding(16.0)
            .gap(8.0)
            .fill(ds.tokens.surface.pane)
            .child(Button::new("return-modal", "Modal Return").build(ds, |_: &mut ShellState| {}))
            .child(
                Button::new("return-workspace", "Workspace Return")
                    .build(ds, |_: &mut ShellState| {}),
            );

        if s.modal_open {
            let body = col()
                .w_full()
                .padding(16.0)
                .gap(8.0)
                .child(sheet_header(
                    "msh",
                    Some(IconId::Settings),
                    "Modal",
                    None,
                    ds,
                    |st: &mut ShellState| st.modal_open = false,
                ))
                .child(
                    Button::new("msh-ok", "OK").build(ds, |st: &mut ShellState| {
                        st.modal_open = false;
                    }),
                );
            root = root.child(
                ModalShell::new("msh", "Modal")
                    .focus_return("return-modal")
                    .build(ds, body, |st: &mut ShellState| st.modal_open = false),
            );
        }

        if s.workspace_open {
            let body = col()
                .w_full()
                .padding(16.0)
                .gap(8.0)
                .child(sheet_header(
                    "wsh",
                    Some(IconId::Settings),
                    "Workspace",
                    None,
                    ds,
                    |st: &mut ShellState| st.workspace_open = false,
                ))
                .child(
                    Button::new("wsh-ok", "Close").build(ds, |st: &mut ShellState| {
                        st.workspace_open = false;
                    }),
                );
            root = root.child(
                WorkspaceShell::new("wsh", "Workspace", (960.0, 640.0))
                    .focus_return("return-workspace")
                    .build(ds, body, |st: &mut ShellState| st.workspace_open = false),
            );
        }

        root
    }

    let mut rt = Runtime::new(
        ShellState {
            modal_open: true,
            workspace_open: false,
        },
        view,
        (960.0, 640.0),
        Env::new(true, 1.0),
    );
    rt.set_tab_visits_controls(true);
    rt.set_system_reduced_motion(true);
    rt.frame(0.0);

    // Modal opened with no prior focused element: Escape dismisses and lands on explicit focus_return.
    send_key(&mut rt, Key::Escape);
    assert!(!rt.state.modal_open);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("return-modal"),
        "ModalShell::focus_return must restore focus to explicit fallback key"
    );

    // Clear focus, open WorkspaceShell, then dismiss via Escape -> lands on return-workspace.
    rt.update(|s, tx| {
        tx.blur();
        s.workspace_open = true;
    });
    rt.frame(0.0);
    send_key(&mut rt, Key::Escape);
    assert!(!rt.state.workspace_open);
    assert_eq!(
        focused_key(&rt).as_deref(),
        Some("return-workspace"),
        "WorkspaceShell::focus_return must restore focus to explicit fallback key"
    );
}

#[test]
fn virtual_list_scroll_thumb_paints_active_blend_space_token() {
    use pp_design::scroll_bar_thumb_for_blend;

    struct ScrollThumbState {
        spec: ThemeSpec,
        use_panel_backdrop: bool,
    }

    fn view(s: &ScrollThumbState, _: &mut Cx<ScrollThumbState>) -> El {
        let resolved = resolve_theme(&s.spec);
        let ds = Ds::from_resolved(&resolved);
        let t = ds.tokens;

        let mut list = VirtualList::new("blend-scroll-list", "Scroll list", 80, 28.0)
            .height(160.0)
            .scrollbar(true);
        if s.use_panel_backdrop {
            list = list.scroll_backdrop(t.surface.panel);
        }

        let font = ds.ty.ui;
        let body_ink = t.ink.body;
        let built = list.build(
            ds,
            |_: &ScrollThumbState, i| Cow::Owned(format!("item-{i}")),
            move |_: &ScrollThumbState, i| {
                row()
                    .w_full()
                    .h(28.0)
                    .px(8.0)
                    .items_center()
                    .child(text(format!("Row {i}")).font(font).color(body_ink))
            },
        );

        col()
            .w_full()
            .h_full()
            .fill(if s.use_panel_backdrop {
                t.surface.panel
            } else {
                t.surface.pane
            })
            .child(built)
    }

    for (name, spec) in [
        ("pocket-dark", ThemeSpec::pocket_dark()),
        ("pocket-light", ThemeSpec::pocket_light()),
        ("lantern", ThemeSpec::lantern()),
    ] {
        let t = resolve_theme(&spec).tokens;
        for (blends_srgb, use_panel_backdrop) in [(true, false), (false, false), (false, true)] {
            let backdrop = if use_panel_backdrop {
                t.surface.panel
            } else {
                t.surface.pane
            };
            let expected_thumb = scroll_bar_thumb_for_blend(&t, backdrop, blends_srgb);

            let mut rt = Runtime::new(
                ScrollThumbState {
                    spec: spec.clone(),
                    use_panel_backdrop,
                },
                view,
                (320.0, 180.0),
                Env::new(true, 1.0),
            );
            rt.set_srgb_blend(blends_srgb);
            rt.frame(0.0);
            rt.frame(0.1);

            let els = rt.elements();
            let thumbs: Vec<_> = els
                .iter()
                .filter(|e| {
                    let fill = e.effective_fill.unwrap_or(e.fill);
                    e.rect[2] >= 3.5
                        && e.rect[2] <= 5.0
                        && e.rect[3] >= 12.0
                        && fill == expected_thumb
                })
                .collect();

            assert!(
                !thumbs.is_empty(),
                "{name} (srgb={blends_srgb}, panel={use_panel_backdrop}): expected visible scroll thumb with active blend-space color {expected_thumb:?}"
            );
        }
    }
}

#[test]
fn button_toggle_and_badge_truncate_label_at_320pt_preserves_icons_shortcuts_and_a11y() {
    use pp_design::typography::{DEFAULT_MONO_STACK, DEFAULT_SANS_STACK, core_font_bytes};
    use rune::RendererKind;

    const LONG_BUTTON_LABEL: &str =
        "Switch active conversation model and workspace execution profile for this session";
    const LONG_BUTTON_ARIA: &str = "Switch active conversation model and workspace execution profile for this session (custom aria)";
    const LONG_TOGGLE_LABEL: &str =
        "Keep live streaming tool output and diagnostic traces pinned to bottom viewport";
    const LONG_BADGE_LABEL: &str =
        "Connected via primary enterprise workspace relay with end-to-end encryption";
    const LONG_BADGE_ARIA: &str =
        "Relay status: Connected via primary enterprise workspace relay with end-to-end encryption";
    const SHORTCUT: &str = "Ctrl Shift K";

    #[derive(Default)]
    struct TruncState {
        btn_hits: usize,
        row_btn_hits: usize,
        tog_pressed: bool,
    }

    fn view(s: &TruncState, cx: &mut Cx<TruncState>) -> El {
        let resolved =
            resolve_theme(&ThemeSpec::pocket_dark().with_motion(MotionPref::Reduced, true));
        let ds = Ds::from_resolved(&resolved);
        cx.reduced_motion(true);

        col()
            .key("trunc-root")
            .w(320.0)
            .h_full()
            .items_start()
            .gap(8.0)
            .fill(ds.tokens.surface.pane)
            .child(
                Button::new("trunc-btn", LONG_BUTTON_LABEL)
                    .primary()
                    .icon(IconId::Sparkle)
                    .trailing_icon(IconId::ChevronDown)
                    .shortcut(SHORTCUT)
                    .truncate_label(true)
                    .build(ds, |st: &mut TruncState| st.btn_hits += 1),
            )
            .child(
                Button::new("trunc-btn-aria", LONG_BUTTON_LABEL)
                    .icon(IconId::Check)
                    .shortcut(SHORTCUT)
                    .aria_label(LONG_BUTTON_ARIA)
                    .tooltip("Full button tooltip")
                    .truncate_label(true)
                    .build(ds, |_: &mut TruncState| {}),
            )
            .child(
                Button::new("trunc-btn-full", LONG_BUTTON_LABEL)
                    .full_width(true)
                    .icon(IconId::Sparkle)
                    .trailing_icon(IconId::ChevronDown)
                    .shortcut(SHORTCUT)
                    .truncate_label(true)
                    .build(ds, |_: &mut TruncState| {}),
            )
            .child(
                Button::new("trunc-btn-blocked", LONG_BUTTON_LABEL)
                    .danger()
                    .icon(IconId::Trash)
                    .availability(Availability::Blocked("Requires owner role"))
                    .truncate_label(true)
                    .build(ds, |_: &mut TruncState| {}),
            )
            .child(
                Toggle::new("trunc-tog", LONG_TOGGLE_LABEL, s.tog_pressed)
                    .icon(IconId::Pin)
                    .truncate_label(true)
                    .build(ds, |st: &mut TruncState| st.tog_pressed = !st.tog_pressed),
            )
            .child(
                Badge::new(LONG_BADGE_LABEL)
                    .key("trunc-badge")
                    .icon(IconId::Sparkle)
                    .tone(BadgeTone::Accent)
                    .truncate_label(true)
                    .build(ds),
            )
            .child(
                Badge::new(LONG_BADGE_LABEL)
                    .key("trunc-badge-aria")
                    .icon(IconId::Check)
                    .aria_label(LONG_BADGE_ARIA)
                    .tooltip("Badge details")
                    .tone(BadgeTone::Ok)
                    .truncate_label(true)
                    .build(ds),
            )
            // Narrow 320 pt rows with a fixed sibling control: only the label shrinks, never icons/shortcuts/siblings.
            .child(
                row()
                    .key("row-btn-wrap")
                    .w(320.0)
                    .items_center()
                    .gap(8.0)
                    .child(
                        Button::new("row-btn", LONG_BUTTON_LABEL)
                            .icon(IconId::Sparkle)
                            .trailing_icon(IconId::ChevronDown)
                            .shortcut(SHORTCUT)
                            .truncate_label(true)
                            .build(ds, |st: &mut TruncState| st.row_btn_hits += 1),
                    )
                    .child(
                        IconButton::new("row-btn-sib", IconId::Settings, "Settings")
                            .build(ds, |_: &mut TruncState| {}),
                    ),
            )
            .child(
                row()
                    .key("row-tog-wrap")
                    .w(320.0)
                    .items_center()
                    .gap(8.0)
                    .child(
                        Toggle::new("row-tog", LONG_TOGGLE_LABEL, false)
                            .icon(IconId::Pin)
                            .truncate_label(true)
                            .build(ds, |_: &mut TruncState| {}),
                    )
                    .child(
                        IconButton::new("row-tog-sib", IconId::Settings, "Settings")
                            .build(ds, |_: &mut TruncState| {}),
                    ),
            )
            .child(
                row()
                    .key("row-badge-wrap")
                    .w(320.0)
                    .items_center()
                    .gap(8.0)
                    .child(
                        Badge::new(LONG_BADGE_LABEL)
                            .key("row-badge")
                            .icon(IconId::Sparkle)
                            .tone(BadgeTone::Warn)
                            .truncate_label(true)
                            .build(ds),
                    )
                    .child(
                        IconButton::new("row-badge-sib", IconId::Settings, "Settings")
                            .build(ds, |_: &mut TruncState| {}),
                    ),
            )
            // Short labels with truncate_label(true) stay uncut and keep natural width.
            .child(
                Button::new("short-btn", "Save")
                    .icon(IconId::Check)
                    .shortcut("Ctrl S")
                    .truncate_label(true)
                    .build(ds, |_: &mut TruncState| {}),
            )
            .child(
                Toggle::new("short-tog", "Pin", false)
                    .icon(IconId::Pin)
                    .truncate_label(true)
                    .build(ds, |_: &mut TruncState| {}),
            )
            .child(
                Badge::new("Ready")
                    .key("short-badge")
                    .icon(IconId::Check)
                    .truncate_label(true)
                    .build(ds),
            )
    }

    fn find_a11y<'a>(node: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
        if node["key"].as_str() == Some(key) {
            return Some(node);
        }
        node["children"]
            .as_array()?
            .iter()
            .find_map(|c| find_a11y(c, key))
    }

    fn first_descendant_name(node: &serde_json::Value) -> Option<&str> {
        if let Some(name) = node["name"].as_str() {
            return Some(name);
        }
        node["children"]
            .as_array()?
            .iter()
            .find_map(first_descendant_name)
    }

    let mut rt = Runtime::new(
        TruncState::default(),
        view,
        (320.0, 720.0),
        Env::new(true, 1.0),
    );
    rt.set_renderer_kind(RendererKind::Cpu);
    for bytes in core_font_bytes() {
        rt.add_static_font(bytes);
    }
    rt.set_font_families(DEFAULT_SANS_STACK, DEFAULT_MONO_STACK);
    rt.set_system_reduced_motion(true);

    let snap = rt.frame_snapshot(0.0);
    let issues = rt.a11y_audit();
    assert!(
        issues.is_empty(),
        "expected 0 a11y_audit issues with truncated labels at 320pt, got: {issues:?}"
    );
    let overflows = rt.overflow_warnings();
    assert!(
        overflows.is_empty(),
        "expected 0 overflow warnings with truncated labels at 320pt, got: {overflows:?}"
    );

    let els = rt.elements();
    let by_key = |key: &str| {
        els.iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing element `{key}`"))
    };
    let children_of = |parent_key: &str| -> Vec<_> {
        let parent = by_key(parent_key);
        let prefix = format!("{}/", parent.path);
        els.iter()
            .filter(|e| !e.exiting && e.path.starts_with(&prefix))
            .collect()
    };
    let assert_inside = |child_name: &str, child: [f32; 4], parent: [f32; 4]| {
        assert!(
            child[0] >= parent[0] - 0.5
                && child[0] + child[2] <= parent[0] + parent[2] + 0.5
                && child[2] > 0.0
                && child[3] > 0.0,
            "{child_name} rect {child:?} escaped parent rect {parent:?}"
        );
    };

    // Every control and sibling stays inside the 320 pt viewport.
    for key in [
        "trunc-btn",
        "trunc-btn-aria",
        "trunc-btn-full",
        "trunc-btn-blocked",
        "trunc-tog",
        "trunc-badge",
        "trunc-badge-aria",
        "row-btn",
        "row-btn-sib",
        "row-tog",
        "row-tog-sib",
        "row-badge",
        "row-badge-sib",
    ] {
        let r = by_key(key).rect;
        assert!(
            r[0] >= -0.5 && r[0] + r[2] <= 320.5,
            "`{key}` overflowed 320pt width: rect={r:?}"
        );
    }

    // Full-width button fills the 320 pt container exactly.
    assert!(
        (by_key("trunc-btn-full").rect[2] - 320.0).abs() <= 0.5,
        "full_width truncated button should span 320pt, got {:?}",
        by_key("trunc-btn-full").rect
    );

    // 1. Button (standalone 320pt, full_width 320pt & inside 320pt row with sibling):
    //    label truncates, leading & trailing icons keep exact 15pt size, shortcut stays intact.
    let icon_md = ControlSize::Md.icon_pt();
    for btn_key in ["trunc-btn", "trunc-btn-full", "row-btn"] {
        let btn = by_key(btn_key);
        assert!(btn.rect[2] >= MIN_HIT_TARGET && btn.rect[3] >= MIN_HIT_TARGET);
        let kids = children_of(btn_key);
        let label = kids
            .iter()
            .find(|e| e.text.as_deref() == Some(LONG_BUTTON_LABEL))
            .unwrap_or_else(|| panic!("{btn_key}: missing label text element"));
        assert!(
            label.truncate && label.text_cut,
            "{btn_key}: label must be truncated and cut at 320pt: {label:?}"
        );
        assert_inside("button-label", label.rect, btn.rect);

        let sc = kids
            .iter()
            .find(|e| e.text.as_deref() == Some(SHORTCUT))
            .unwrap_or_else(|| panic!("{btn_key}: missing shortcut element"));
        assert!(
            !sc.truncate && !sc.text_cut,
            "{btn_key}: shortcut must not truncate: {sc:?}"
        );
        assert_inside("button-shortcut", sc.rect, btn.rect);

        let icons: Vec<_> = kids
            .iter()
            .filter(|e| {
                e.text.is_none()
                    && (e.rect[2] - icon_md).abs() <= 0.5
                    && (e.rect[3] - icon_md).abs() <= 0.5
            })
            .collect();
        assert_eq!(
            icons.len(),
            2,
            "{btn_key}: expected both leading and trailing icons unshrunk at {icon_md}pt, kids={kids:?}"
        );
        for (idx, ic) in icons.iter().enumerate() {
            assert_inside(&format!("{btn_key}-icon-{idx}"), ic.rect, btn.rect);
        }
        // Leading icon precedes label; trailing icon and shortcut follow label.
        assert!(icons[0].rect[0] + icons[0].rect[2] <= label.rect[0] + 0.5);
        assert!(label.rect[0] + label.rect[2] <= icons[1].rect[0] + 0.5);
        assert!(icons[1].rect[0] + icons[1].rect[2] <= sc.rect[0] + 0.5);
    }

    // 2. Toggle (standalone 320pt & inside 320pt row with sibling):
    for tog_key in ["trunc-tog", "row-tog"] {
        let tog = by_key(tog_key);
        assert!(tog.rect[2] >= MIN_HIT_TARGET && tog.rect[3] >= MIN_HIT_TARGET);
        let kids = children_of(tog_key);
        let label = kids
            .iter()
            .find(|e| e.text.as_deref() == Some(LONG_TOGGLE_LABEL))
            .unwrap_or_else(|| panic!("{tog_key}: missing label text element"));
        assert!(
            label.truncate && label.text_cut,
            "{tog_key}: label must be truncated and cut at 320pt: {label:?}"
        );
        assert_inside("toggle-label", label.rect, tog.rect);

        let icon = kids
            .iter()
            .find(|e| {
                e.text.is_none()
                    && (e.rect[2] - icon_md).abs() <= 0.5
                    && (e.rect[3] - icon_md).abs() <= 0.5
            })
            .unwrap_or_else(|| panic!("{tog_key}: missing unshrunk {icon_md}pt icon"));
        assert_inside("toggle-icon", icon.rect, tog.rect);
        assert!(icon.rect[0] + icon.rect[2] <= label.rect[0] + 0.5);
    }

    // 3. Badge (standalone 320pt & inside 320pt row with sibling):
    for badge_key in ["trunc-badge", "trunc-badge-aria", "row-badge"] {
        let badge = by_key(badge_key);
        let kids = children_of(badge_key);
        let label = kids
            .iter()
            .find(|e| e.text.as_deref() == Some(LONG_BADGE_LABEL))
            .unwrap_or_else(|| panic!("{badge_key}: missing label text element"));
        assert!(
            label.truncate && label.text_cut,
            "{badge_key}: label must be truncated and cut at 320pt: {label:?}"
        );
        assert_inside("badge-label", label.rect, badge.rect);

        let icon = kids
            .iter()
            .find(|e| {
                e.text.is_none()
                    && (e.rect[2] - 11.5).abs() <= 0.5
                    && (e.rect[3] - 11.5).abs() <= 0.5
            })
            .unwrap_or_else(|| panic!("{badge_key}: missing unshrunk 11.5pt icon"));
        assert_inside("badge-icon", icon.rect, badge.rect);
        assert!(icon.rect[0] + icon.rect[2] <= label.rect[0] + 0.5);
    }

    // 4. Short-label controls with truncate_label(true) do not cut and stay well under 320pt.
    for (key, expected_text) in [
        ("short-btn", "Save"),
        ("short-tog", "Pin"),
        ("short-badge", "Ready"),
    ] {
        let el = by_key(key);
        assert!(
            el.rect[2] < 200.0,
            "`{key}` should keep natural width: {:?}",
            el.rect
        );
        let label = children_of(key)
            .into_iter()
            .find(|e| e.text.as_deref() == Some(expected_text))
            .unwrap_or_else(|| panic!("{key}: missing short label `{expected_text}`"));
        assert!(
            label.truncate && !label.text_cut,
            "{key}: short label must not be cut: {label:?}"
        );
    }

    // 5. Painted text stream proves ellipsis truncation on long labels while shortcuts remain whole.
    let painted_texts: Vec<&str> = snap
        .snapshot
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            PaintCommand::Text(run) => Some(run.display.as_ref()),
            _ => None,
        })
        .collect();
    assert!(
        painted_texts.iter().any(|s| *s == SHORTCUT),
        "shortcut `{SHORTCUT}` must paint untruncated, got: {painted_texts:?}"
    );
    assert!(
        painted_texts
            .iter()
            .any(|s| s.starts_with("Switch active") && s.ends_with('…')),
        "button label must paint with ellipsis, got: {painted_texts:?}"
    );
    assert!(
        painted_texts
            .iter()
            .any(|s| s.starts_with("Keep live") && s.ends_with('…')),
        "toggle label must paint with ellipsis, got: {painted_texts:?}"
    );
    assert!(
        painted_texts
            .iter()
            .any(|s| s.starts_with("Connected via") && s.ends_with('…')),
        "badge label must paint with ellipsis, got: {painted_texts:?}"
    );

    // 6. Accessibility tree retains complete untruncated accessible names and explicit tooltips.
    let tree: serde_json::Value =
        serde_json::from_str(&rt.accessibility_json().to_string()).expect("valid a11y json");
    assert_eq!(
        find_a11y(&tree, "trunc-btn").and_then(|n| n["name"].as_str()),
        Some(LONG_BUTTON_LABEL)
    );
    assert_eq!(
        find_a11y(&tree, "row-btn").and_then(|n| n["name"].as_str()),
        Some(LONG_BUTTON_LABEL)
    );
    let aria_btn = find_a11y(&tree, "trunc-btn-aria").expect("trunc-btn-aria in a11y tree");
    assert_eq!(aria_btn["name"].as_str(), Some(LONG_BUTTON_ARIA));
    assert_eq!(
        aria_btn["description"].as_str(),
        Some("Full button tooltip")
    );

    let blocked_btn =
        find_a11y(&tree, "trunc-btn-blocked").expect("trunc-btn-blocked in a11y tree");
    assert_eq!(blocked_btn["name"].as_str(), Some(LONG_BUTTON_LABEL));
    assert_eq!(
        blocked_btn["description"].as_str(),
        Some("Requires owner role")
    );

    assert_eq!(
        find_a11y(&tree, "trunc-tog").and_then(|n| n["name"].as_str()),
        Some(LONG_TOGGLE_LABEL)
    );
    assert_eq!(
        find_a11y(&tree, "row-tog").and_then(|n| n["name"].as_str()),
        Some(LONG_TOGGLE_LABEL)
    );

    assert_eq!(
        find_a11y(&tree, "trunc-badge").and_then(first_descendant_name),
        Some(LONG_BADGE_LABEL)
    );
    assert_eq!(
        find_a11y(&tree, "row-badge").and_then(first_descendant_name),
        Some(LONG_BADGE_LABEL)
    );
    let aria_badge = find_a11y(&tree, "trunc-badge-aria").expect("trunc-badge-aria in a11y tree");
    assert_eq!(aria_badge["name"].as_str(), Some(LONG_BADGE_ARIA));
    assert_eq!(aria_badge["description"].as_str(), Some("Badge details"));

    // 7. Hovering a truncated label reveals its full untruncated text via expansion tooltip,
    //    while hovering an uncut short label produces no expansion tooltip.
    let trunc_btn_label_rect = children_of("trunc-btn")
        .into_iter()
        .find(|e| e.text.as_deref() == Some(LONG_BUTTON_LABEL))
        .expect("trunc-btn label")
        .rect;
    rt.pointer_move(
        trunc_btn_label_rect[0] + trunc_btn_label_rect[2] * 0.5,
        trunc_btn_label_rect[1] + trunc_btn_label_rect[3] * 0.5,
    );
    rt.frame(0.0);
    let hover_snap = rt.frame_snapshot(1.0);
    let hover_texts: Vec<&str> = hover_snap
        .snapshot
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            PaintCommand::Text(run) => Some(run.display.as_ref()),
            _ => None,
        })
        .collect();
    assert!(
        hover_texts.iter().any(|s| *s == LONG_BUTTON_LABEL),
        "hovering truncated button label must show full untruncated tooltip text, got: {hover_texts:?}"
    );

    // 8. Interactive truncated controls remain clickable.
    rt.click("trunc-btn");
    rt.click("row-btn");
    rt.click("trunc-tog");
    rt.frame(0.0);
    assert_eq!(rt.state.btn_hits, 1);
    assert_eq!(rt.state.row_btn_hits, 1);
    assert!(rt.state.tog_pressed);
}

#[test]
fn button_toggle_and_badge_default_truncate_off_preserves_untruncated_rendering() {
    use pp_design::typography::{DEFAULT_MONO_STACK, DEFAULT_SANS_STACK, core_font_bytes};
    use rune::RendererKind;

    const LONG_BUTTON_LABEL: &str =
        "Switch active conversation model and workspace execution profile for this session";
    const LONG_TOGGLE_LABEL: &str =
        "Keep live streaming tool output and diagnostic traces pinned to bottom viewport";
    const LONG_BADGE_LABEL: &str =
        "Connected via primary enterprise workspace relay with end-to-end encryption";

    fn view(_: &(), cx: &mut Cx<()>) -> El {
        let resolved =
            resolve_theme(&ThemeSpec::pocket_dark().with_motion(MotionPref::Reduced, true));
        let ds = Ds::from_resolved(&resolved);
        cx.reduced_motion(true);

        col()
            .key("default-root")
            .w(320.0)
            .h_full()
            .items_start()
            .gap(8.0)
            .fill(ds.tokens.surface.pane)
            .child(
                Button::new("def-btn", LONG_BUTTON_LABEL)
                    .icon(IconId::Sparkle)
                    .shortcut("Ctrl K")
                    .build(ds, |_: &mut ()| {}),
            )
            .child(
                Toggle::new("def-tog", LONG_TOGGLE_LABEL, false)
                    .icon(IconId::Pin)
                    .build(ds, |_: &mut ()| {}),
            )
            .child(
                Badge::new(LONG_BADGE_LABEL)
                    .key("def-badge")
                    .icon(IconId::Sparkle)
                    .build(ds),
            )
    }

    let mut rt = Runtime::new((), view, (320.0, 320.0), Env::new(true, 1.0));
    rt.set_renderer_kind(RendererKind::Cpu);
    for bytes in core_font_bytes() {
        rt.add_static_font(bytes);
    }
    rt.set_font_families(DEFAULT_SANS_STACK, DEFAULT_MONO_STACK);
    rt.set_system_reduced_motion(true);

    let snap = rt.frame_snapshot(0.0);
    let els = rt.elements();
    let by_key = |key: &str| {
        els.iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("missing `{key}`"))
    };

    for (key, full_label) in [
        ("def-btn", LONG_BUTTON_LABEL),
        ("def-tog", LONG_TOGGLE_LABEL),
        ("def-badge", LONG_BADGE_LABEL),
    ] {
        let container = by_key(key);
        assert!(
            container.rect[2] > 320.0,
            "`{key}` with default truncate_label(false) should keep natural untruncated width > 320pt, got {:?}",
            container.rect
        );
        let prefix = format!("{}/", container.path);
        let label = els
            .iter()
            .find(|e| {
                !e.exiting && e.path.starts_with(&prefix) && e.text.as_deref() == Some(full_label)
            })
            .unwrap_or_else(|| panic!("{key}: missing label text element"));
        assert!(
            !label.truncate && !label.text_cut,
            "`{key}` with default truncate_label(false) must not enable truncation: {label:?}"
        );
    }

    let painted_texts: Vec<&str> = snap
        .snapshot
        .commands
        .iter()
        .filter_map(|cmd| match cmd {
            PaintCommand::Text(run) => Some(run.display.as_ref()),
            _ => None,
        })
        .collect();
    assert!(painted_texts.contains(&LONG_BUTTON_LABEL));
    assert!(painted_texts.contains(&LONG_TOGGLE_LABEL));
    assert!(painted_texts.contains(&LONG_BADGE_LABEL));
}

#[test]
fn badge_link_rendered_contrast_meets_wcag_aa_across_looks_densities_surfaces_and_blend_modes() {
    use pp_design::tokens::{
        composite_over_for_blend, contrast_over_for_blend, delta_e_oklab, to_srgb_u8,
    };

    #[derive(Clone, Copy)]
    enum Backdrop {
        Pane,
        Panel,
        Card,
        Card2,
        Sheet,
        CodeBg,
        Raised,
    }

    impl Backdrop {
        const ALL: &'static [(&'static str, Self)] = &[
            ("pane", Self::Pane),
            ("panel", Self::Panel),
            ("card", Self::Card),
            ("card_2", Self::Card2),
            ("sheet", Self::Sheet),
            ("code_bg", Self::CodeBg),
            ("raised", Self::Raised),
        ];

        fn color(self, t: &pp_design::DesignTokens) -> Color {
            match self {
                Self::Pane => t.surface.pane,
                Self::Panel => t.surface.panel,
                Self::Card => t.surface.card,
                Self::Card2 => t.surface.card_2,
                Self::Sheet => t.surface.sheet,
                Self::CodeBg => t.surface.code_bg,
                Self::Raised => t.surface.raised,
            }
        }
    }

    struct LinkBadgeProbe {
        spec: ThemeSpec,
        backdrop: Backdrop,
    }

    fn view(s: &LinkBadgeProbe, cx: &mut Cx<LinkBadgeProbe>) -> El {
        cx.reduced_motion(true);
        let resolved = resolve_theme(&s.spec);
        let ds = Ds::from_resolved(&resolved);
        let bg = s.backdrop.color(ds.tokens);

        row()
            .key("probe-root")
            .w_full()
            .h_full()
            .padding(16.0)
            .gap(8.0)
            .items_center()
            .fill(bg)
            .child(
                Badge::new("Remote")
                    .key("link-soft")
                    .icon(IconId::External)
                    .tone(BadgeTone::Link)
                    .build(ds),
            )
            .child(
                Badge::new("SolidLink")
                    .key("link-solid")
                    .tone(BadgeTone::Link)
                    .solid(true)
                    .build(ds),
            )
            .child(
                Badge::new("AccentRef")
                    .key("accent-soft")
                    .tone(BadgeTone::Accent)
                    .build(ds),
            )
            .child(
                StatusDot::new(BadgeTone::Link)
                    .label("Remote link")
                    .build(ds),
            )
    }

    let themes = [
        ("pocket-dark", ThemeSpec::pocket_dark()),
        ("pocket-light", ThemeSpec::pocket_light()),
        ("lantern", ThemeSpec::lantern()),
    ];

    for (theme_name, base_spec) in &themes {
        for &density in Density::ALL {
            let spec = base_spec
                .clone()
                .with_density(density)
                .with_motion(MotionPref::Reduced, true);
            let tokens = resolve_theme(&spec).tokens;

            for &(plane_name, backdrop) in Backdrop::ALL {
                let surface = backdrop.color(&tokens);

                for blends_srgb in [true, false] {
                    let mode_name = if blends_srgb { "srgb" } else { "linear" };
                    let ctx = format!("{theme_name}/{density:?}/{plane_name}/{mode_name}");

                    let mut rt = Runtime::new(
                        LinkBadgeProbe {
                            spec: spec.clone(),
                            backdrop,
                        },
                        view,
                        (420.0, 96.0),
                        Env::new(true, 1.0),
                    );
                    rt.set_system_reduced_motion(true);
                    rt.set_srgb_blend(blends_srgb);
                    let snap = rt.frame_snapshot(0.0);
                    assert_eq!(
                        snap.snapshot.srgb_blend, blends_srgb,
                        "{ctx}: FrameSnapshot.srgb_blend must reflect Runtime::set_srgb_blend"
                    );

                    let issues = rt.a11y_audit();
                    assert!(
                        issues.is_empty(),
                        "{ctx}: expected 0 a11y_audit issues, got {issues:?}"
                    );
                    assert!(
                        rt.overflow_warnings().is_empty(),
                        "{ctx}: unexpected overflow warnings"
                    );

                    let find_fill_with_idx = |key: &str| {
                        snap.snapshot
                            .commands
                            .iter()
                            .find_map(|cmd| match cmd {
                                PaintCommand::Fill {
                                    element_index,
                                    key: Some(k),
                                    role: "surface",
                                    color,
                                    ..
                                } if k.as_ref() == key => Some((*element_index, *color)),
                                _ => None,
                            })
                            .unwrap_or_else(|| panic!("{ctx}: missing Fill for {key}"))
                    };
                    let find_border = |elem_idx: Option<usize>| {
                        snap.snapshot.commands.iter().find_map(|cmd| match cmd {
                            PaintCommand::Border {
                                element_index,
                                color,
                                ..
                            } if *element_index == elem_idx => Some(*color),
                            _ => None,
                        })
                    };
                    let find_text_color = |display: &str| {
                        snap.snapshot
                            .commands
                            .iter()
                            .find_map(|cmd| match cmd {
                                PaintCommand::Text(run) if run.display.as_ref() == display => {
                                    Some(run.color)
                                }
                                _ => None,
                            })
                            .unwrap_or_else(|| panic!("{ctx}: missing Text `{display}`"))
                    };

                    let (_, rendered_backdrop) = find_fill_with_idx("probe-root");
                    assert_eq!(
                        rendered_backdrop, surface,
                        "{ctx}: rendered backdrop fill must match expected surface"
                    );

                    // Soft BadgeTone::Link rendered contrast against actual blend-space composited
                    // badge fill over the emitted backdrop fill.
                    let (soft_idx, soft_fill) = find_fill_with_idx("link-soft");
                    let soft_border = find_border(soft_idx)
                        .unwrap_or_else(|| panic!("{ctx}: missing Border for link-soft"));
                    let soft_ink = find_text_color("Remote");
                    let (expected_soft_fill, expected_soft_ink, expected_soft_border) =
                        BadgeTone::Link.badge_colors_for_blend(&tokens, false, blends_srgb);
                    assert_eq!(
                        soft_fill, expected_soft_fill,
                        "{ctx}: emitted soft fill must match active blend-space resolution"
                    );
                    assert_eq!(
                        soft_border, expected_soft_border,
                        "{ctx}: emitted soft border must match active blend-space resolution"
                    );
                    assert_eq!(
                        soft_ink, expected_soft_ink,
                        "{ctx}: emitted soft ink must match active blend-space resolution"
                    );
                    if !blends_srgb {
                        assert!(
                            (soft_fill.a - 0.14).abs() > 1e-3,
                            "{ctx}: linear-blended soft fill must carry srgb_equivalent alpha (got {})",
                            soft_fill.a
                        );
                        assert!(
                            (soft_border.a - 0.42).abs() > 1e-3,
                            "{ctx}: linear-blended soft border must carry srgb_equivalent alpha (got {})",
                            soft_border.a
                        );
                    }
                    let soft_bg = composite_over_for_blend(
                        soft_fill,
                        rendered_backdrop,
                        snap.snapshot.srgb_blend,
                    );
                    let soft_cr =
                        contrast_over_for_blend(soft_ink, soft_bg, snap.snapshot.srgb_blend);
                    assert!(
                        soft_cr >= WCAG_AA_TEXT,
                        "{ctx}: rendered soft BadgeTone::Link contrast {soft_cr:.3} < {WCAG_AA_TEXT} (ink={soft_ink:?}, fill={soft_fill:?}, composited={soft_bg:?})"
                    );

                    // Solid BadgeTone::Link rendered contrast against actual blend-space composited
                    // badge fill.
                    let (_, solid_fill) = find_fill_with_idx("link-solid");
                    let solid_ink = find_text_color("SolidLink");
                    let (expected_solid_fill, expected_solid_ink, _) =
                        BadgeTone::Link.badge_colors_for_blend(&tokens, true, blends_srgb);
                    assert_eq!(
                        solid_fill, expected_solid_fill,
                        "{ctx}: emitted solid fill must match active blend-space resolution"
                    );
                    assert_eq!(
                        solid_ink, expected_solid_ink,
                        "{ctx}: emitted solid ink must match active blend-space resolution"
                    );
                    let solid_bg = composite_over_for_blend(
                        solid_fill,
                        rendered_backdrop,
                        snap.snapshot.srgb_blend,
                    );
                    let solid_cr =
                        contrast_over_for_blend(solid_ink, solid_bg, snap.snapshot.srgb_blend);
                    assert!(
                        solid_cr >= WCAG_AA_TEXT,
                        "{ctx}: rendered solid BadgeTone::Link contrast {solid_cr:.3} < {WCAG_AA_TEXT}"
                    );

                    // In Pocket Dark & Light, link badge ink stays blue (b > r) and distinct from
                    // coral Accent in both blend modes.
                    if *theme_name == "pocket-dark" || *theme_name == "pocket-light" {
                        let accent_ink = find_text_color("AccentRef");
                        let [r, _, b] = to_srgb_u8(soft_ink);
                        assert!(
                            b > r,
                            "{ctx}: expected blue link ink, got rgb={:?}",
                            to_srgb_u8(soft_ink)
                        );
                        assert!(
                            delta_e_oklab(soft_ink, accent_ink) > 0.15,
                            "{ctx}: rendered BadgeTone::Link ink must stay distinct from coral BadgeTone::Accent"
                        );
                    }
                }
            }
        }
    }

    // Live runtime blend-mode switching (sRGB -> linear -> sRGB) on the same Runtime updates
    // emitted BadgeTone::Link fills/inks cleanly and maintains >= 4.5:1 rendered contrast.
    for (theme_name, base_spec) in &themes {
        let spec = base_spec.clone().with_motion(MotionPref::Reduced, true);
        let tokens = resolve_theme(&spec).tokens;
        let surface = Backdrop::Raised.color(&tokens);
        let mut rt = Runtime::new(
            LinkBadgeProbe {
                spec,
                backdrop: Backdrop::Raised,
            },
            view,
            (420.0, 96.0),
            Env::new(true, 1.0),
        );
        rt.set_system_reduced_motion(true);

        for blends_srgb in [true, false, true] {
            rt.set_srgb_blend(blends_srgb);
            rt.frame(0.0);
            let snap = rt.frame_snapshot(1.0);
            assert_eq!(snap.snapshot.srgb_blend, blends_srgb);

            let soft_fill = snap
                .snapshot
                .commands
                .iter()
                .find_map(|cmd| match cmd {
                    PaintCommand::Fill {
                        key: Some(k),
                        role: "surface",
                        color,
                        ..
                    } if k.as_ref() == "link-soft" => Some(*color),
                    _ => None,
                })
                .expect("link-soft surface fill");
            let soft_ink = snap
                .snapshot
                .commands
                .iter()
                .find_map(|cmd| match cmd {
                    PaintCommand::Text(run) if run.display.as_ref() == "Remote" => Some(run.color),
                    _ => None,
                })
                .expect("link-soft text color");
            let (expected_fill, expected_ink, _) =
                BadgeTone::Link.badge_colors_for_blend(&tokens, false, blends_srgb);
            assert_eq!(
                soft_fill, expected_fill,
                "{theme_name} live toggle (srgb={blends_srgb}): soft fill mismatch"
            );
            assert_eq!(
                soft_ink, expected_ink,
                "{theme_name} live toggle (srgb={blends_srgb}): soft ink mismatch"
            );
            let eff_bg = composite_over_for_blend(soft_fill, surface, blends_srgb);
            let cr = contrast_over_for_blend(soft_ink, eff_bg, blends_srgb);
            assert!(
                cr >= WCAG_AA_TEXT,
                "{theme_name} live toggle (srgb={blends_srgb}): contrast {cr:.3} < {WCAG_AA_TEXT}"
            );
        }
    }
}

#[test]
fn badge_link_hover_focus_truncation_and_a11y_semantics() {
    use pp_design::a11y::{ensure_hit_target, focus_ring};
    use pp_design::typography::{DEFAULT_MONO_STACK, DEFAULT_SANS_STACK, core_font_bytes};
    use rune::{Cursor, RendererKind};
    use rune_kit::headless;

    const LONG_LINK_LABEL: &str =
        "origin/feat/pp-design-link-badge-contract-with-full-accessible-name";
    const SHORT_LINK_LABEL: &str = "Remote";
    const EXPLICIT_TIP: &str = "Tracks upstream remote branch";
    const CUSTOM_ARIA: &str = "Remote branch origin/main";
    const INTERACTIVE_TIP: &str = "Open remote branch details";

    struct LinkBehaviorState {
        spec: ThemeSpec,
        activations: usize,
    }

    fn view(s: &LinkBehaviorState, cx: &mut Cx<LinkBehaviorState>) -> El {
        cx.reduced_motion(true);
        let resolved = resolve_theme(&s.spec);
        let ds = Ds::from_resolved(&resolved);
        let t = ds.tokens;

        // Documented interactive/focusable wrapper pattern around non-interactive BadgeTone::Link:
        // 1) Truncated interactive link badge: inner Badge provides `help_when_truncated` expansion
        //    on hover while the outer `headless::Button` owns >= 24pt hit target, `focus_ring`,
        //    `role="link"`, full untruncated `label`, and `description`.
        let interactive_visual = ensure_hit_target(focus_ring(
            row()
                .key("badge-link-interactive")
                .shrink()
                .min_w(0.0)
                .max_w_full()
                .items_center()
                .justify_center()
                .px(2.0)
                .radius(t.radius.pill)
                .hover_fill(t.surface.hover)
                .press_fill(t.surface.pressed)
                .cursor(Cursor::Pointer)
                .hit()
                .child(
                    Badge::new(LONG_LINK_LABEL)
                        .icon(IconId::External)
                        .tone(BadgeTone::Link)
                        .truncate_label(true)
                        .build(ds),
                ),
            t,
        ));
        let interactive_link = headless::Button::new(interactive_visual)
            .label(LONG_LINK_LABEL)
            .description(INTERACTIVE_TIP)
            .press_on_return(true)
            .on_press(|st: &mut LinkBehaviorState| st.activations += 1)
            .build()
            .role("link");

        // 2) Short interactive link badge with explicit hover tooltip on the outer wrapper.
        let interactive_tip_visual = ensure_hit_target(focus_ring(
            row()
                .key("badge-link-interactive-tip")
                .items_center()
                .justify_center()
                .px(2.0)
                .radius(t.radius.pill)
                .hover_fill(t.surface.hover)
                .press_fill(t.surface.pressed)
                .cursor(Cursor::Pointer)
                .hit()
                .help(INTERACTIVE_TIP)
                .child(
                    Badge::new(SHORT_LINK_LABEL)
                        .icon(IconId::External)
                        .tone(BadgeTone::Link)
                        .build(ds)
                        .a11y_hidden(),
                ),
            t,
        ));
        let interactive_tip_link = headless::Button::new(interactive_tip_visual)
            .label(SHORT_LINK_LABEL)
            .press_on_return(true)
            .on_press(|st: &mut LinkBehaviorState| st.activations += 1)
            .build()
            .role("link");

        col()
            .key("link-behavior-root")
            .w(240.0)
            .h_full()
            .items_start()
            .padding(12.0)
            .gap(8.0)
            .fill(t.surface.pane)
            .child(
                Badge::new(SHORT_LINK_LABEL)
                    .key("badge-link-static")
                    .icon(IconId::External)
                    .tone(BadgeTone::Link)
                    .build(ds),
            )
            .child(
                Badge::new(LONG_LINK_LABEL)
                    .key("badge-link-trunc")
                    .icon(IconId::External)
                    .tone(BadgeTone::Link)
                    .truncate_label(true)
                    .build(ds),
            )
            .child(
                Badge::new(SHORT_LINK_LABEL)
                    .key("badge-link-short")
                    .icon(IconId::External)
                    .tone(BadgeTone::Link)
                    .truncate_label(true)
                    .build(ds),
            )
            .child(
                Badge::new(LONG_LINK_LABEL)
                    .key("badge-link-tip")
                    .icon(IconId::External)
                    .tone(BadgeTone::Link)
                    .tooltip(EXPLICIT_TIP)
                    .truncate_label(true)
                    .build(ds),
            )
            .child(
                Badge::new(SHORT_LINK_LABEL)
                    .key("badge-link-aria")
                    .tone(BadgeTone::Link)
                    .aria_label(CUSTOM_ARIA)
                    .tooltip(EXPLICIT_TIP)
                    .build(ds),
            )
            .child(interactive_link)
            .child(interactive_tip_link)
    }

    fn find_a11y<'a>(node: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
        if node["key"].as_str() == Some(key) {
            return Some(node);
        }
        node["children"]
            .as_array()?
            .iter()
            .find_map(|c| find_a11y(c, key))
    }

    fn first_descendant_name(node: &serde_json::Value) -> Option<&str> {
        if let Some(name) = node["name"].as_str() {
            return Some(name);
        }
        node["children"]
            .as_array()?
            .iter()
            .find_map(first_descendant_name)
    }

    let cases = [
        ("pocket-dark/comfortable", ThemeSpec::pocket_dark()),
        (
            "pocket-light/compact",
            ThemeSpec::pocket_light().with_density(Density::Compact),
        ),
        (
            "lantern/tight",
            ThemeSpec::lantern().with_density(Density::Tight),
        ),
    ];

    for (case_name, raw_spec) in cases {
        let spec = raw_spec.with_motion(MotionPref::Reduced, true);
        let mut rt = Runtime::new(
            LinkBehaviorState {
                spec,
                activations: 0,
            },
            view,
            (240.0, 420.0),
            Env::new(true, 1.0),
        );
        rt.set_renderer_kind(RendererKind::Cpu);
        for bytes in core_font_bytes() {
            rt.add_static_font(bytes);
        }
        rt.set_font_families(DEFAULT_SANS_STACK, DEFAULT_MONO_STACK);
        rt.set_system_reduced_motion(true);
        rt.set_tab_visits_controls(true);

        rt.frame(0.0);
        rt.frame(0.05);
        let rest_paint = rt.paint_at_scale(1.0).expect("rest paint");
        assert!(
            !rest_paint.instances.is_empty(),
            "{case_name}: rest paint must have painted instances"
        );
        let rest_snap = rt.frame_snapshot(0.05);

        // 1. Clean a11y audit & zero overflow warnings across themes and densities.
        let issues = rt.a11y_audit();
        assert!(
            issues.is_empty(),
            "{case_name}: expected 0 a11y_audit issues, got: {issues:?}"
        );
        let overflows = rt.overflow_warnings();
        assert!(
            overflows.is_empty(),
            "{case_name}: expected 0 overflow warnings, got: {overflows:?}"
        );

        let els = rt.elements();
        let by_key = |key: &str| {
            els.iter()
                .find(|e| !e.exiting && e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("{case_name}: missing element `{key}`"))
        };
        let children_of = |parent_key: &str| -> Vec<_> {
            let parent = by_key(parent_key);
            let prefix = format!("{}/", parent.path);
            els.iter()
                .filter(|e| !e.exiting && e.path.starts_with(&prefix))
                .collect()
        };

        // 2. Standalone Badge is non-interactive (not focusable), while wrapped interactive link
        //    badge IS focusable and meets >= 24x24pt target floor.
        assert!(
            !by_key("badge-link-static").focusable,
            "{case_name}: standalone Badge must remain non-focusable"
        );
        assert!(
            !by_key("badge-link-trunc").focusable,
            "{case_name}: truncated standalone Badge must remain non-focusable"
        );
        let interactive_el = by_key("badge-link-interactive");
        assert!(
            interactive_el.focusable,
            "{case_name}: wrapped interactive link badge must be focusable"
        );
        assert!(
            interactive_el.rect[2] >= MIN_HIT_TARGET - 0.1
                && interactive_el.rect[3] >= MIN_HIT_TARGET - 0.1,
            "{case_name}: interactive link badge must meet >= 24pt target floor: {:?}",
            interactive_el.rect
        );

        // 3. Truncated BadgeTone::Link elides visibly with ellipsis while keeping 11.5pt icon intact.
        let trunc_kids = children_of("badge-link-trunc");
        let trunc_label = trunc_kids
            .iter()
            .find(|e| e.text.as_deref() == Some(LONG_LINK_LABEL))
            .expect("truncated link badge text");
        assert!(
            trunc_label.truncate && trunc_label.text_cut,
            "{case_name}: truncated link badge must cut at 240pt"
        );
        let trunc_icon = trunc_kids
            .iter()
            .find(|e| {
                e.text.is_none()
                    && (e.rect[2] - 11.5).abs() <= 0.5
                    && (e.rect[3] - 11.5).abs() <= 0.5
            })
            .expect("truncated link badge icon");
        assert!(trunc_icon.rect[0] + trunc_icon.rect[2] <= trunc_label.rect[0] + 0.5);

        let short_label = children_of("badge-link-short")
            .into_iter()
            .find(|e| e.text.as_deref() == Some(SHORT_LINK_LABEL))
            .expect("short link badge text");
        assert!(
            short_label.truncate && !short_label.text_cut,
            "{case_name}: short link badge must not be cut"
        );

        let rest_texts: Vec<&str> = rest_snap
            .snapshot
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                PaintCommand::Text(run) => Some(run.display.as_ref()),
                _ => None,
            })
            .collect();
        assert!(
            rest_texts
                .iter()
                .any(|s| s.starts_with("origin/feat/") && s.ends_with('…')),
            "{case_name}: truncated link badge must paint with ellipsis, got {rest_texts:?}"
        );

        // 4. Accessibility tree preserves full untruncated names, descriptions, and link role.
        let tree: serde_json::Value =
            serde_json::from_str(&rt.accessibility_json().to_string()).expect("valid a11y json");
        assert_eq!(
            find_a11y(&tree, "badge-link-static").and_then(first_descendant_name),
            Some(SHORT_LINK_LABEL)
        );
        assert_eq!(
            find_a11y(&tree, "badge-link-trunc").and_then(first_descendant_name),
            Some(LONG_LINK_LABEL)
        );
        let tip_node = find_a11y(&tree, "badge-link-tip").expect("badge-link-tip a11y node");
        assert_eq!(tip_node["name"].as_str(), Some(LONG_LINK_LABEL));
        assert_eq!(tip_node["description"].as_str(), Some(EXPLICIT_TIP));

        let aria_node = find_a11y(&tree, "badge-link-aria").expect("badge-link-aria a11y node");
        assert_eq!(aria_node["name"].as_str(), Some(CUSTOM_ARIA));
        assert_eq!(aria_node["description"].as_str(), Some(EXPLICIT_TIP));

        let interactive_node =
            find_a11y(&tree, "badge-link-interactive").expect("badge-link-interactive a11y node");
        assert_eq!(interactive_node["role"].as_str(), Some("link"));
        assert_eq!(interactive_node["name"].as_str(), Some(LONG_LINK_LABEL));
        assert_eq!(
            interactive_node["description"].as_str(),
            Some(INTERACTIVE_TIP)
        );

        // 5. Hovering truncated BadgeTone::Link reveals full untruncated expansion tooltip.
        let trunc_rect = trunc_label.rect;
        rt.pointer_move(
            trunc_rect[0] + trunc_rect[2] * 0.5,
            trunc_rect[1] + trunc_rect[3] * 0.5,
        );
        rt.frame(0.0);
        let hover_trunc_snap = rt.frame_snapshot(1.0);
        let hover_trunc_texts: Vec<&str> = hover_trunc_snap
            .snapshot
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                PaintCommand::Text(run) => Some(run.display.as_ref()),
                _ => None,
            })
            .collect();
        assert!(
            hover_trunc_texts.contains(&LONG_LINK_LABEL),
            "{case_name}: hovering truncated link badge must reveal full untruncated tooltip text, got {hover_trunc_texts:?}"
        );

        // 6. Hovering explicit-tooltip BadgeTone::Link reveals its explicit tooltip.
        let tip_rect = by_key("badge-link-tip").rect;
        rt.pointer_move(
            tip_rect[0] + tip_rect[2] * 0.5,
            tip_rect[1] + tip_rect[3] * 0.5,
        );
        rt.frame(1.0);
        let hover_tip_snap = rt.frame_snapshot(2.0);
        let hover_tip_texts: Vec<&str> = hover_tip_snap
            .snapshot
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                PaintCommand::Text(run) => Some(run.display.as_ref()),
                _ => None,
            })
            .collect();
        assert!(
            hover_tip_texts.contains(&EXPLICIT_TIP),
            "{case_name}: hovering tooltipped link badge must show explicit tooltip, got {hover_tip_texts:?}"
        );

        // 6b. Hovering truncated interactive link badge reveals full untruncated expansion tooltip,
        //     and hovering explicit-tooltip interactive link badge reveals INTERACTIVE_TIP.
        let interactive_rect = interactive_el.rect;
        rt.pointer_move(
            interactive_rect[0] + interactive_rect[2] * 0.5,
            interactive_rect[1] + interactive_rect[3] * 0.5,
        );
        rt.frame(2.0);
        let hover_int_snap = rt.frame_snapshot(3.0);
        let hover_int_texts: Vec<&str> = hover_int_snap
            .snapshot
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                PaintCommand::Text(run) => Some(run.display.as_ref()),
                _ => None,
            })
            .collect();
        assert!(
            hover_int_texts.contains(&LONG_LINK_LABEL),
            "{case_name}: hovering truncated interactive link badge must reveal full untruncated expansion tooltip, got {hover_int_texts:?}"
        );

        let interactive_tip_rect = by_key("badge-link-interactive-tip").rect;
        rt.pointer_move(
            interactive_tip_rect[0] + interactive_tip_rect[2] * 0.5,
            interactive_tip_rect[1] + interactive_tip_rect[3] * 0.5,
        );
        rt.frame(3.0);
        let hover_int_tip_snap = rt.frame_snapshot(4.0);
        let hover_int_tip_texts: Vec<&str> = hover_int_tip_snap
            .snapshot
            .commands
            .iter()
            .filter_map(|cmd| match cmd {
                PaintCommand::Text(run) => Some(run.display.as_ref()),
                _ => None,
            })
            .collect();
        assert!(
            hover_int_tip_texts.contains(&INTERACTIVE_TIP),
            "{case_name}: hovering explicit-tooltip interactive link badge must show tooltip, got {hover_int_tip_texts:?}"
        );

        // Move pointer off badges before keyboard focus check.
        rt.pointer_move(1.0, 1.0);
        rt.frame(4.1);

        // 7. Keyboard Tab lands visible focus ring on wrapped interactive link badge, and
        //    both Enter and click activate it.
        send_key(&mut rt, Key::Tab);
        assert_eq!(
            focused_key(&rt).as_deref(),
            Some("badge-link-interactive"),
            "{case_name}: Tab must focus wrapped interactive link badge"
        );
        let focused_paint = rt.paint_at_scale(1.0).expect("focused paint");
        assert!(
            focused_paint.instances.len() > rest_paint.instances.len(),
            "{case_name}: visible focus ring must add painted instances on interactive link badge (rest={}, focused={})",
            rest_paint.instances.len(),
            focused_paint.instances.len()
        );
        let focused_snap = rt.frame_snapshot(4.2);
        let expected_ring = resolve_theme(&rt.state.spec).tokens.accent.focus_ring;
        let has_focus_ring = focused_snap.snapshot.commands.iter().any(|cmd| match cmd {
            PaintCommand::Outline {
                width,
                offset,
                color,
                ..
            } => {
                *color == expected_ring
                    && (*width - pp_design::FOCUS_RING_WIDTH).abs() < 0.01
                    && (*offset - pp_design::FOCUS_RING_OFFSET).abs() < 0.01
            }
            _ => false,
        });
        assert!(
            has_focus_ring,
            "{case_name}: focused interactive link badge must paint visible 2px focus ring with accent.focus_ring"
        );

        send_key(&mut rt, Key::Enter);
        assert_eq!(
            rt.state.activations, 1,
            "{case_name}: Enter on focused interactive link badge must activate callback"
        );

        rt.click("badge-link-interactive");
        rt.frame(3.3);
        assert_eq!(
            rt.state.activations, 2,
            "{case_name}: pointer click on interactive link badge must activate callback"
        );
    }
}
