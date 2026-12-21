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
    sheet_header,
};
use pp_design::tokens::{Density, ThemeSpec, resolve_theme};
use rune::{Cx, El, Env, Key, KeyEvent, Mods, Runtime, TextEdit, col, row, text};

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
