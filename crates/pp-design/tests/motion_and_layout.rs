//! Motion mathematics (settling, Fluid overshoot, retarget velocity continuity, reduced-motion
//! instant behavior) and responsive column + dock budget layout tests.

use pp_design::layout::{
    COMPOSER_POPUP_FLOAT_MIN_HEIGHT, ColumnMetrics, ColumnWidth, ComposerPopupPlacement,
    DOCK_CONVERSATION_FLOOR, DOCK_LEAST_CONVERSATION, DOCK_SHARE, DockInput, SIDEBAR_DEFAULT_WIDTH,
    SIDEBAR_MAX_WIDTH, SIDEBAR_MIN_WIDTH, clamp_hit_target, clamp_sidebar_width,
    fit_composer_popup, fit_dock, ideal_measure_px, line_height_px, width_bucket_8pt,
};
use pp_design::motion::{
    CONTROL_SPRING, FLUID_FOLD_SPRING, FLUID_SPRING, FOLD_SPRING, MAX_SETTLE_SECONDS,
    MAX_STAGGER_INDEX, MotionLevel, MotionPolicy, MotionPref, POPOVER_SPRING, RetargetableSpring,
    STAGGER, SWITCH_SPRING, T_EXIT, T_FADE, T_GLIDE, T_HOVER, T_IN, T_OUT, T_SPRING,
    VISIBLE_ENTRANCE_WINDOW,
};
use pp_design::tokens::{Density, SpacingScale, ThemeLook};
use rune::{Anim, Color, Cx, Env, PaintCommand, Runtime, Spring, col, el};

#[test]
fn web_motion_durations_and_policy_matrix_match_spec() {
    assert_eq!(T_HOVER, 0.14);
    assert_eq!(T_OUT, 0.15);
    assert_eq!(T_EXIT, 0.15);
    assert_eq!(T_FADE, 0.175);
    assert_eq!(T_IN, 0.41);
    assert_eq!(T_GLIDE, 0.42);
    assert_eq!(T_SPRING, 0.56);
    assert_eq!(STAGGER, 0.024);

    assert_eq!(
        MotionPolicy::resolve(MotionPref::Auto, false).level,
        MotionLevel::Full
    );
    assert_eq!(
        MotionPolicy::resolve(MotionPref::Auto, true).level,
        MotionLevel::Reduced
    );
    assert_eq!(
        MotionPolicy::resolve(MotionPref::Full, true).level,
        MotionLevel::Full
    );
    assert_eq!(
        MotionPolicy::resolve(MotionPref::Fluid, true).level,
        MotionLevel::Fluid
    );
    assert_eq!(
        MotionPolicy::resolve(MotionPref::Reduced, false).level,
        MotionLevel::Reduced
    );

    let full = MotionPolicy::full();
    assert_eq!(full.stagger_delay(0), 0.0);
    assert!((full.stagger_delay(3) - 3.0 * STAGGER).abs() < 1e-6);
    assert!(
        (full.stagger_delay(MAX_STAGGER_INDEX + 2) - (MAX_STAGGER_INDEX as f32) * STAGGER).abs()
            < 1e-6
    );
    assert_eq!(full.stagger_delay(VISIBLE_ENTRANCE_WINDOW), 0.0);

    let reduced = MotionPolicy::reduced();
    assert_eq!(reduced.stagger_delay(2), 0.0);
    assert_eq!(reduced.control_spring(), Spring::NONE);
    assert_eq!(reduced.switch_spring(), Spring::NONE);
    assert_eq!(reduced.sheet_spring(), Spring::NONE);
    assert_eq!(reduced.fold_spring(), Spring::NONE);
    assert!(!reduced.morphs_layout());
    assert!(!full.morphs_layout());
    assert_eq!(full.fold_spring(), FOLD_SPRING);
    let fluid = MotionPolicy::fluid();
    assert_eq!(fluid.fold_spring(), FLUID_FOLD_SPRING);
    assert!(fluid.morphs_layout());
}

#[test]
fn critically_damped_springs_settle_monotonically_within_budget() {
    let full = MotionPolicy::full();
    for (name, spec) in [
        ("control", CONTROL_SPRING),
        ("switch", SWITCH_SPRING),
        ("popover", POPOVER_SPRING),
    ] {
        let mut s = RetargetableSpring::new(0.0, spec);
        s.animate_to(100.0, full, 0.0);

        let mut prev = 0.0_f32;
        for step in 1..=65 {
            let t = step as f64 * 0.01;
            let val = s.sample(t);
            assert!(
                val >= prev - 1e-3 && val <= 100.05,
                "{name}: critically damped spring must be monotonic without overshoot (t={t}, prev={prev}, val={val})"
            );
            prev = val;
        }

        assert!(
            s.is_settled(MAX_SETTLE_SECONDS),
            "{name}: settle_time={} exceeded budget {MAX_SETTLE_SECONDS}s",
            s.settle_time()
        );
        assert!((s.sample(MAX_SETTLE_SECONDS) - 100.0).abs() < 0.05);
    }
}

#[test]
fn fluid_spring_exhibits_small_controlled_overshoot_and_settles() {
    let fluid = MotionPolicy::fluid();
    let mut s = RetargetableSpring::new(0.0, FLUID_SPRING);
    s.animate_to(100.0, fluid, 0.0);

    let mut peak = 0.0_f32;
    for step in 1..=120 {
        let t = step as f64 * 0.01;
        peak = peak.max(s.sample(t));
    }
    assert!(
        peak > 100.5 && peak < 105.0,
        "expected gentle ~1-4% Fluid overshoot, got peak={peak}"
    );
    assert!(s.is_settled(1.5), "Fluid spring must settle cleanly");
    assert!((s.sample(1.5) - 100.0).abs() < 0.05);
}

#[test]
fn interrupted_retarget_preserves_position_and_velocity_continuity() {
    let fluid = MotionPolicy::fluid();
    let mut s = RetargetableSpring::new(0.0, FLUID_SPRING);
    s.animate_to(100.0, fluid, 0.0);

    // Interrupt mid-flight at t = 0.06s when velocity is high and positive.
    let t_int = 0.06;
    let pos_before = s.sample(t_int);
    let vel_before = s.velocity(t_int);
    assert!(pos_before > 5.0 && pos_before < 95.0);
    assert!(
        vel_before > 50.0,
        "expected strong positive velocity, got {vel_before}"
    );

    // Reverse target back to 0.0 mid-flight.
    s.retarget(0.0, fluid, t_int);
    let pos_after = s.sample(t_int);
    let vel_after = s.velocity(t_int);

    // C1 continuity: zero jump in position AND zero jump in velocity at the interrupt instant.
    assert!(
        (pos_after - pos_before).abs() < 1e-3,
        "position discontinuity on retarget: before={pos_before}, after={pos_after}"
    );
    assert!(
        (vel_after - vel_before).abs() < 1e-2,
        "velocity discontinuity on retarget: before={vel_before}, after={vel_after}"
    );

    // Momentum carries it slightly further before smoothly reversing back to 0.0.
    let pos_shortly_after = s.sample(t_int + 0.01);
    assert!(pos_shortly_after > pos_after);
    assert!(s.is_settled(t_int + 1.5));
    assert!(s.sample(t_int + 1.5).abs() < 0.05);
}

#[test]
fn gesture_release_handoff_and_reduced_motion_instant_snap() {
    let fluid = MotionPolicy::fluid();
    let mut s = RetargetableSpring::new(10.0, FLUID_SPRING);
    s.release(400.0, 100.0, fluid, 0.0);
    assert!((s.sample(0.0) - 10.0).abs() < 1e-3);
    assert!((s.velocity(0.0) - 400.0).abs() < 1e-2);
    assert!(s.sample(0.02) > 15.0);

    // Reduced motion snaps immediately on animate_to, retarget, and release.
    let reduced = MotionPolicy::reduced();
    let mut r = RetargetableSpring::new(0.0, FLUID_SPRING);
    r.animate_to(100.0, reduced, 0.5);
    assert_eq!(r.sample(0.5), 100.0);
    assert_eq!(r.velocity(0.5), 0.0);
    assert!(r.is_settled(0.5));

    r.retarget(25.0, reduced, 0.52);
    assert_eq!(r.sample(0.52), 25.0);
    assert!(r.is_settled(0.52));

    r.release(900.0, 50.0, reduced, 0.6);
    assert_eq!(r.sample(0.6), 50.0);
    assert_eq!(r.velocity(0.6), 0.0);
}

#[test]
fn responsive_column_widths_match_web_formulas() {
    // Pocket Comfortable: clamp(720, 72%, 1000), composer == transcript
    assert_eq!(
        ColumnMetrics::compute(ThemeLook::Pocket, ColumnWidth::Comfortable, 600.0, 15.0),
        ColumnMetrics {
            transcript: 600.0,
            composer: 600.0,
            gutter: 0.0
        }
    );
    assert_eq!(
        ColumnMetrics::compute(ThemeLook::Pocket, ColumnWidth::Comfortable, 1200.0, 15.0),
        ColumnMetrics {
            transcript: 864.0,
            composer: 864.0,
            gutter: 0.0
        }
    );
    assert_eq!(
        ColumnMetrics::compute(ThemeLook::Pocket, ColumnWidth::Comfortable, 2000.0, 15.0),
        ColumnMetrics {
            transcript: 1000.0,
            composer: 1000.0,
            gutter: 0.0
        }
    );

    // Wide: clamp(720, 92%, 1600), composer = min(avail, raw + 48)
    assert_eq!(
        ColumnMetrics::compute(ThemeLook::Pocket, ColumnWidth::Wide, 1200.0, 15.0),
        ColumnMetrics {
            transcript: 1104.0,
            composer: 1152.0,
            gutter: 0.0
        }
    );
    assert_eq!(
        ColumnMetrics::compute(ThemeLook::Pocket, ColumnWidth::Wide, 2400.0, 15.0),
        ColumnMetrics {
            transcript: 1600.0,
            composer: 1648.0,
            gutter: 0.0
        }
    );

    // Full: 100%
    assert_eq!(
        ColumnMetrics::compute(ThemeLook::Pocket, ColumnWidth::Full, 1440.0, 15.0),
        ColumnMetrics {
            transcript: 1440.0,
            composer: 1440.0,
            gutter: 0.0
        }
    );

    // Lantern Comfortable: clamp(36 * text + 56, 64%, 1080), composer = transcript - 8
    // At text=15 -> min_measure = 596; at avail=1200 -> 64% = 768
    assert_eq!(
        ColumnMetrics::compute(ThemeLook::Lantern, ColumnWidth::Comfortable, 1200.0, 15.0),
        ColumnMetrics {
            transcript: 768.0,
            composer: 760.0,
            gutter: 0.0
        }
    );
    // At text=24 -> min_measure = 36*24+56 = 920; at avail=1200 -> 64%=768 clamped up to 920
    assert_eq!(
        ColumnMetrics::compute(ThemeLook::Lantern, ColumnWidth::Comfortable, 1200.0, 24.0),
        ColumnMetrics {
            transcript: 920.0,
            composer: 912.0,
            gutter: 0.0
        }
    );
    // At avail=2400 -> capped at 1080
    assert_eq!(
        ColumnMetrics::compute(ThemeLook::Lantern, ColumnWidth::Comfortable, 2400.0, 15.0),
        ColumnMetrics {
            transcript: 1080.0,
            composer: 1072.0,
            gutter: 0.0
        }
    );
}

#[test]
fn density_spacing_sidebar_and_measure_helpers() {
    let comfy = SpacingScale::for_look_and_density(ThemeLook::Pocket, Density::Comfortable);
    let compact = SpacingScale::for_look_and_density(ThemeLook::Pocket, Density::Compact);
    let tight = SpacingScale::for_look_and_density(ThemeLook::Pocket, Density::Tight);

    assert_eq!((comfy.x, comfy.y, comfy.leading), (1.0, 1.0, 1.56));
    assert_eq!((compact.x, compact.y, compact.leading), (0.85, 0.70, 1.50));
    assert_eq!((tight.x, tight.y, tight.leading), (0.70, 0.45, 1.40));
    assert!(tight.sy(20.0) < compact.sy(20.0) && compact.sy(20.0) < comfy.sy(20.0));
    assert_eq!(tight.sy_floor(20.0, 12.0), 12.0);

    assert_eq!(clamp_sidebar_width(100.0), SIDEBAR_MIN_WIDTH);
    assert_eq!(clamp_sidebar_width(900.0), SIDEBAR_MAX_WIDTH);
    assert_eq!(clamp_sidebar_width(f32::NAN), SIDEBAR_DEFAULT_WIDTH);
    assert_eq!(line_height_px(15.0, comfy), 23.0);
    assert_eq!(ideal_measure_px(15.0, 72.0), 540.0);
    assert_eq!(width_bucket_8pt(727.9), 720);
    assert_eq!(width_bucket_8pt(728.0), 728);
    assert_eq!(clamp_hit_target(16.0), 24.0);
    assert_eq!(clamp_hit_target(36.0), 36.0);
}

#[test]
fn dock_budget_enforces_share_compaction_folding_floor_and_short_mode() {
    assert_eq!(DOCK_SHARE, 0.45);
    assert_eq!(DOCK_LEAST_CONVERSATION, 0.30);
    assert_eq!(DOCK_CONVERSATION_FLOOR, 0.25);

    // 1. Generous viewport: no compaction, no capping, full queue shown.
    let comfy = fit_dock(&DockInput {
        pane_height: 900.0,
        composer_chrome_height: 112.0,
        fixed_bars_full: 44.0,
        fixed_bars_compact: 28.0,
        queue_total: 76.0,
        queue_row: 36.0,
        ..DockInput::default()
    });
    assert!(!comfy.compact_bars);
    assert!(!comfy.short_dock);
    assert!(!comfy.dock_capped);
    assert!(!comfy.queue_folded);
    assert!(!comfy.show_queue_count);
    assert!(comfy.queue_height >= 76.0);

    // 2. Unfolded list + queue in constrained viewport: queue folds to count while list keeps >= 1 row.
    let folded = fit_dock(&DockInput {
        pane_height: 520.0,
        composer_chrome_height: 120.0,
        fixed_bars_full: 110.0,
        fixed_bars_compact: 72.0,
        queue_total: 120.0,
        queue_row: 36.0,
        list_total: 220.0,
        list_min_row: 44.0,
        ..DockInput::default()
    });
    assert!(folded.queue_folded);
    assert!(folded.show_queue_count);
    assert_eq!(folded.queue_height, 0.0);
    assert!(folded.list_height >= 44.0);

    // 3. Heavy bars leaving < 30% trigger compact_bars, and a tall unfolded row crossing the
    //    25% conversation floor caps dock scroll without triggering outer short_dock scroll.
    let capped = fit_dock(&DockInput {
        pane_height: 500.0,
        composer_chrome_height: 100.0,
        fixed_bars_full: 260.0,
        fixed_bars_compact: 220.0,
        queue_total: 0.0,
        list_total: 160.0,
        list_min_row: 120.0,
        ..DockInput::default()
    });
    assert!(capped.compact_bars);
    assert!(capped.dock_capped);
    assert!(!capped.short_dock);
    let max_h = capped.dock_max_height.expect("capped max height");
    assert!(capped.shared_room - max_h >= capped.conversation_floor - 1.0);

    // 4. Impossible short viewport enters short_dock (outer scroll) while keeping approval floor.
    let short = fit_dock(&DockInput {
        pane_height: 300.0,
        composer_chrome_height: 120.0,
        fixed_bars_full: 140.0,
        fixed_bars_compact: 100.0,
        approval_min_height: 120.0,
        ..DockInput::default()
    });
    assert!(short.short_dock);
    assert_eq!(short.conversation_floor, 120.0);

    // 5. Expanded queued message expands queue_height up to available limit (`web/dock.js:246-254`).
    let opened_q = fit_dock(&DockInput {
        pane_height: 700.0,
        composer_chrome_height: 112.0,
        queue_total: 240.0,
        queue_row: 36.0,
        opened_queue_reach: 210.0,
        ..DockInput::default()
    });
    assert!(opened_q.queue_height >= 210.0);

    // 6. Peek strip computes `--peek-limit` on fine pointers, omitted on coarse touch pointers.
    let with_peek_fine = fit_dock(&DockInput {
        pane_height: 720.0,
        composer_chrome_height: 112.0,
        editor_height: 44.0,
        has_peek_strip: true,
        coarse_pointer: false,
        ..DockInput::default()
    });
    assert!(with_peek_fine.peek_editor_limit.is_some_and(|h| h > 200.0));
    let with_peek_coarse = fit_dock(&DockInput {
        has_peek_strip: true,
        coarse_pointer: true,
        ..DockInput::default()
    });
    assert_eq!(with_peek_coarse.peek_editor_limit, None);

    // 7. Composer popup out-of-flow placement (`web/composer.js` 0.36.8 fix #622).
    assert_eq!(COMPOSER_POPUP_FLOAT_MIN_HEIGHT, 112.0);
    assert_eq!(
        fit_composer_popup(111.9),
        ComposerPopupPlacement {
            floating: false,
            max_height: None,
        }
    );
    assert_eq!(
        fit_composer_popup(112.0),
        ComposerPopupPlacement {
            floating: true,
            max_height: Some(112.0),
        }
    );
    assert_eq!(
        fit_composer_popup(240.8),
        ComposerPopupPlacement {
            floating: true,
            max_height: Some(240.0),
        }
    );

    // 8. Exact `web/dock.js:46,190-205,237-255` parity:
    // (a) `clamp(v, low, high) = Math.max(low, Math.min(high, v))` lets `low` win when `low > high`.
    // Here pane_height = 200 -> 28% = 56, but queue_row = 70 (> 56): queue keeps at least queue_row.
    let low_wins_queue = fit_dock(&DockInput {
        pane_height: 200.0,
        composer_chrome_height: 40.0,
        queue_total: 140.0,
        queue_row: 70.0,
        ..DockInput::default()
    });
    assert!(
        low_wins_queue.queue_height >= 70.0,
        "web/dock.js:46,239 low must win over high when queue_row > 0.28 * pane_height: got {}",
        low_wins_queue.queue_height
    );

    // (b) Measured row height below 24pt is NOT artificially inflated to 24pt (matches web/dock.js:182,193).
    let compact_rows = fit_dock(&DockInput {
        pane_height: 700.0,
        composer_chrome_height: 80.0,
        queue_total: 40.0,
        queue_row: 18.0,
        list_total: 100.0,
        list_min_row: 18.0,
        ..DockInput::default()
    });
    assert!(!compact_rows.queue_folded);
    assert_eq!(compact_rows.queue_height, 40.0);

    // (c) Two-row queue floor (`2 * queue_row + gap`) wins over 14% cap in list+queue split when list still fits.
    // pane = 800, composer = 100 -> together = 700, room = 315; 14% of 800 = 112 (6*rem = 96).
    // queue_row = 60, gap = 2 -> two_rows = 122 (> 96), truncated (< 200) so queue_margin (3) + count_h (24) are also taken:
    // list gets 315 - (122 + 3 + 24) = 166 >= list_least (41).
    let two_row_floor = fit_dock(&DockInput {
        pane_height: 800.0,
        composer_chrome_height: 100.0,
        queue_total: 200.0,
        queue_row: 60.0,
        queue_gap: 2.0,
        list_total: 260.0,
        list_min_row: 40.0,
        ..DockInput::default()
    });
    assert!(!two_row_floor.queue_folded);
    assert!(
        (two_row_floor.queue_height - 122.0).abs() < 0.01,
        "expected two-row floor 122.0 (low > 6*rem / 14% high), got {}",
        two_row_floor.queue_height
    );
    assert!(
        (two_row_floor.list_height - 166.0).abs() < 0.01,
        "expected list_height 166.0 (= 315 - 122 - 3 margin - 24 count_h), got {}",
        two_row_floor.list_height
    );

    // (d) Short-dock waiting-team approval reservation (`web/dock.js:210-220`) uses
    // `max(list_least, waiting_approval_reach)` without clipping by `list_total`.
    let waiting_short = fit_dock(&DockInput {
        pane_height: 300.0,
        composer_chrome_height: 120.0,
        fixed_bars_full: 140.0,
        fixed_bars_compact: 100.0,
        list_total: 80.0,
        list_min_row: 40.0,
        waiting_approval_reach: 118.0,
        ..DockInput::default()
    });
    assert!(waiting_short.short_dock);
    assert!(
        (waiting_short.list_height - 118.0).abs() < 0.01,
        "waiting_approval_reach must be preserved in short_dock without list_total clamping: got {}",
        waiting_short.list_height
    );
}

#[test]
fn dock_budget_viewport_height_caps_and_pre_compaction_peek_reserve_match_web() {
    // 1. `web/dock.js:183` — `listMost = Math.min(listAll, innerHeight * 0.4, 22 * rem)` uses
    //    viewport height (`innerHeight`), not the reduced pane room after topbar/peeks.
    //    pane_height = 550 (room), composer = 0 -> together = 550, share room = 247.5.
    //    If pane_height were used, 0.40 * 550 = 220 would cap list_height at 220;
    //    with viewport_height = 800, 0.40 * 800 = 320 (> 22*14 = 308), so list gets 247.5 -> ceil 248.
    let list_cap = fit_dock(&DockInput {
        pane_height: 550.0,
        viewport_height: Some(800.0),
        composer_chrome_height: 0.0,
        list_total: 260.0,
        list_min_row: 36.0,
        ..DockInput::default()
    });
    assert_eq!(list_cap.list_height, 248.0);

    // Conversely, if viewport_height is explicitly smaller than pane_height, viewport_height caps it.
    let list_cap_small_vp = fit_dock(&DockInput {
        pane_height: 700.0,
        viewport_height: Some(500.0),
        composer_chrome_height: 0.0,
        list_total: 260.0,
        list_min_row: 36.0,
        ..DockInput::default()
    });
    assert_eq!(list_cap_small_vp.list_height, 200.0);

    // 2. `web/dock.js:190` — `queueMost = Math.min(queueAll, innerHeight * 0.14, 6 * rem)` uses
    //    viewport height when sharing with an unfolded list.
    //    pane_height = 500, viewport_height = 600, composer = 40 -> together = 460, room = 207.
    //    rem = 16 (6*rem = 96), list_total = 80, queue_total = 120, queue_row = 28, gap = 4, margin = 6.
    //    room - list_most - margin = 207 - 80 - 6 = 121; 0.14 * 600 = 84 (vs 0.14 * 500 = 70).
    let list_and_queue_cap = fit_dock(&DockInput {
        pane_height: 500.0,
        viewport_height: Some(600.0),
        composer_chrome_height: 40.0,
        rem: 16.0,
        list_total: 80.0,
        list_min_row: 36.0,
        queue_total: 120.0,
        queue_row: 28.0,
        queue_gap: 4.0,
        queue_margin: 6.0,
        ..DockInput::default()
    });
    assert!(!list_and_queue_cap.queue_folded);
    assert_eq!(list_and_queue_cap.queue_height, 84.0);

    // 3. `web/dock.js:235-238` — queue-only `most` uses `innerHeight * 0.28`, not `pane_height * 0.28`.
    //    pane_height = 500, viewport_height = 650, composer = 0 -> together = 500, room = 225.
    //    rem = 16 (12*rem = 192, count_h = 24), queue_total = 220, queue_row = 32, margin = 6.
    //    room - margin - count_h = 195; 0.28 * 650 = 182 (vs 0.28 * 500 = 140).
    let queue_only_cap = fit_dock(&DockInput {
        pane_height: 500.0,
        viewport_height: Some(650.0),
        composer_chrome_height: 0.0,
        rem: 16.0,
        queue_total: 220.0,
        queue_row: 32.0,
        queue_margin: 6.0,
        ..DockInput::default()
    });
    assert_eq!(queue_only_cap.queue_height, 182.0);

    // 4. `web/dock.js:91-97,165-170` — `--peek-limit` reserve uses uncompacted `fixed_bars_full`
    //    (computed inside `shared(dock, minimumRoom + fixed)` BEFORE bar compaction), NOT the
    //    post-compaction `fixed_bars_compact`.
    //    pane_height = 700 (room), viewport_height = 900 (also pane_client_height fallback),
    //    composer = 112, editor = 44 -> non_editor_chrome = 68, together = 588.
    //    rem = 14 -> minimum_room = 84. fixed_bars_full = 440, fixed_bars_compact = 140.
    //    Compaction triggers because 588 - 440 = 148 < 588 * 0.30 (176.4).
    //    Pre-compaction reserve = max(84 + 440, 900 / 5) = max(524, 180) = 524.
    //    limit = floor(700 - 68 - 524) = 108 (post-compaction bug gave 408).
    let peek_before_compaction = fit_dock(&DockInput {
        pane_height: 700.0,
        viewport_height: Some(900.0),
        composer_chrome_height: 112.0,
        editor_height: 44.0,
        rem: 14.0,
        fixed_bars_full: 440.0,
        fixed_bars_compact: 140.0,
        has_peek_strip: true,
        coarse_pointer: false,
        ..DockInput::default()
    });
    assert!(peek_before_compaction.compact_bars);
    assert_eq!(peek_before_compaction.peek_editor_limit, Some(108.0));

    // 5. `web/dock.js:91-97` — when `pane.clientHeight / 5` exceeds `minimumRoom + fixed_full`,
    //    reserve uses `pane_client_height / 5` (distinct from reduced `pane_height` room and
    //    from `viewport_height` when a pane is shorter than the window).
    //    pane_height = 500 (room), pane_client_height = 800, viewport_height = 1000,
    //    composer = 112, editor = 44 -> non_editor_chrome = 68, rem = 14 -> minimum_room = 84.
    //    reserve = max(84 + 0, 800 / 5) = 160 (pane_height/5 = 100; viewport_height/5 = 200).
    //    limit = floor(500 - 68 - 160) = 272.
    let peek_pane_client_reserve = fit_dock(&DockInput {
        pane_height: 500.0,
        pane_client_height: Some(800.0),
        viewport_height: Some(1000.0),
        composer_chrome_height: 112.0,
        editor_height: 44.0,
        rem: 14.0,
        has_peek_strip: true,
        coarse_pointer: false,
        ..DockInput::default()
    });
    assert!(!peek_pane_client_reserve.compact_bars);
    assert_eq!(peek_pane_client_reserve.peek_editor_limit, Some(272.0));
}

#[test]
fn motion_policy_animated_states_cover_loaded_meter_fold_and_exit_tween() {
    let full = MotionPolicy::full();
    let fluid = MotionPolicy::fluid();
    let reduced = MotionPolicy::reduced();

    // 1. exit_tween() is finite and identical across Full and Fluid, instant under Reduced.
    assert_eq!(reduced.exit_tween(), Anim::INSTANT);
    assert_ne!(full.exit_tween(), Anim::INSTANT);
    assert_eq!(full.exit_tween(), fluid.exit_tween());
    assert_ne!(
        fluid.exit_tween(),
        fluid.exit(),
        "Fluid exit_tween() must use finite tween rather than spring tail"
    );

    // 2. meter_anim() resolves ease-out curves in Full/Fluid and Anim::INSTANT under Reduced.
    assert_eq!(reduced.meter_anim(), Anim::INSTANT);
    assert_ne!(full.meter_anim(), Anim::INSTANT);
    assert_ne!(fluid.meter_anim(), Anim::INSTANT);
    assert_ne!(
        full.meter_anim(),
        fluid.meter_anim(),
        "Full (EASE_OUT) and Fluid (EASE_GLIDE) meter_anim curves must stay distinct"
    );

    // 3. fold_growth() enforces clipped, mask-free, zero-line-lag fold with policy fold_spring().
    for (name, policy) in [("full", full), ("fluid", fluid), ("reduced", reduced)] {
        let g = policy.fold_growth();
        assert_eq!(g.spring, policy.fold_spring(), "{name}: fold_growth spring");
        assert!(g.edge.clip, "{name}: fold_growth must clip");
        assert_eq!(g.edge.mask_max, 0.0, "{name}: fold_growth mask_max");
        assert!(!g.edge.line_lag, "{name}: fold_growth line_lag");
    }

    // 4. apply_loaded() fades opacity 0 -> 1 in Full/Fluid and paints immediately at opacity 1 under Reduced.
    struct LoadedState {
        is_reduced: bool,
        policy: MotionPolicy,
    }
    fn loaded_view(s: &LoadedState, cx: &mut Cx<LoadedState>) -> rune::El {
        cx.reduced_motion(s.is_reduced);
        col().key("loaded-root").size(200.0, 100.0).child(
            s.policy
                .apply_loaded(el().key("loaded-card").size(120.0, 40.0).fill(Color::WHITE)),
        )
    }

    for (is_reduced, policy) in [(false, fluid), (true, reduced)] {
        let mut rt = Runtime::new(
            LoadedState { is_reduced, policy },
            loaded_view,
            (200.0, 100.0),
            Env::new(true, 1.0),
        );
        rt.set_system_reduced_motion(is_reduced);

        let card_alpha = |rt: &mut Runtime<LoadedState>, dt: f64| -> f32 {
            let snap = rt.frame_snapshot(dt);
            let mut group_alpha = 1.0_f32;
            let mut stack = Vec::new();
            for cmd in &snap.snapshot.commands {
                match cmd {
                    PaintCommand::PushOpacityGroup(a) => {
                        stack.push(group_alpha);
                        group_alpha *= *a;
                    }
                    PaintCommand::PushTransform(_) | PaintCommand::PushClip(_) => {
                        stack.push(group_alpha);
                    }
                    PaintCommand::Pop => {
                        group_alpha = stack.pop().unwrap_or(1.0);
                    }
                    PaintCommand::Fill {
                        key: Some(k),
                        role: "surface",
                        color,
                        ..
                    } if k.as_ref() == "loaded-card" => {
                        return color.a * group_alpha;
                    }
                    _ => {}
                }
            }
            0.0
        };

        let alpha_t0 = card_alpha(&mut rt, 0.0);
        let alpha_mid = card_alpha(&mut rt, 0.08);
        let alpha_end = card_alpha(&mut rt, 0.25);

        if is_reduced {
            assert!(
                (alpha_t0 - 1.0).abs() < 0.02,
                "Reduced apply_loaded must be opaque at frame 0, got {alpha_t0}"
            );
            assert_eq!(rt.next_wake(), None);
        } else {
            assert!(
                alpha_t0 < 0.1,
                "Animated apply_loaded must start faded out at t=0, got {alpha_t0}"
            );
            assert!(
                alpha_mid > alpha_t0 && alpha_mid < 0.99,
                "Animated apply_loaded must progress mid-fade (t0={alpha_t0}, mid={alpha_mid})"
            );
            assert!(
                (alpha_end - 1.0).abs() < 0.02,
                "Animated apply_loaded must settle to opacity 1.0, got {alpha_end}"
            );
            assert_eq!(
                rt.next_wake(),
                None,
                "apply_loaded must settle with zero idle wakes"
            );
        }
    }
}
