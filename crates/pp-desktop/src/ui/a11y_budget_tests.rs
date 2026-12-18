//! WP-40 (L-028): accessibility budget per view. Each test renders one view with the demo
//! fixtures, runs `Runtime::a11y_audit`, and checks that each count is at most the count that
//! the WP-40 audit measured. A change that adds an issue fails here; a fix lowers the budget.
//! The full list and the fix packages are in `ppd-polish-hq/issues/A11Y-AUDIT.md`.

use pp_state::{ActiveModal, ConnectionStatus};
use rune::{A11yAuditRule, Env, Runtime};

use crate::app_state::{DesktopState, WorkspaceBoard};

/// Roles that must take keyboard focus on their own. Composite items (`tab`, `menuitem`,
/// `option`, `radio`) use a roving focus, so only 1 of them is a Tab stop: they are left out.
const INTERACTIVE_ROLES: &[&str] = &["button", "link", "checkbox", "switch", "combobox"];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Counts {
    unnamed_control: usize,
    label_in_name: usize,
    small_target: usize,
    focus_role: usize,
    unnamed_image: usize,
    duplicate_name: usize,
    /// Visible, enabled elements with an interactive role that do not take focus.
    raw_hit_no_focus: usize,
}

fn base_state() -> DesktopState {
    let mut st = DesktopState::new_with_demo(None, None, true);
    st.apply_scene("chat");
    st.app.demo_mode = false;
    st.app.server_url = "https://pocket.example.test".into();
    st.app.connection = ConnectionStatus::Connected {
        url: st.app.server_url.clone(),
    };
    st.app.user.id = "u-me".into();
    st.app.user.role = "owner".into();
    st
}

#[derive(Debug, Clone, Copy)]
enum View {
    Home,
    Session,
    NewSession,
    RunningBoard,
}

#[inline(never)]
fn measure(view: View, size: (f32, f32)) -> Counts {
    let mut st = base_state();
    match view {
        View::Home => st.app.active_session = None,
        View::Session => {}
        View::NewSession => st.app.active_modal = Some(ActiveModal::NewSession),
        View::RunningBoard => st.workspace_board = Some(WorkspaceBoard::Running),
    }
    let mut rt = Runtime::new(st, crate::ui::render_root, size, Env::new(true, 1.0));
    for step in 1..=6 {
        rt.frame(f64::from(step) * 0.25);
    }
    count(&rt)
}

fn count(rt: &Runtime<DesktopState>) -> Counts {
    let issues = rt.a11y_audit();
    let rule = |r: A11yAuditRule| issues.iter().filter(|i| i.rule == r).count();
    let raw_hit_no_focus = rt
        .elements()
        .iter()
        .filter(|e| {
            !e.exiting
                && !e.disabled
                && !e.inert
                && !e.focusable
                && e.visible[2] > 0.0
                && e.visible[3] > 0.0
                && INTERACTIVE_ROLES.contains(&e.role)
        })
        .count();

    Counts {
        unnamed_control: rule(A11yAuditRule::UnnamedControl),
        label_in_name: rule(A11yAuditRule::LabelInNameMismatch),
        small_target: rule(A11yAuditRule::SmallTarget),
        focus_role: rule(A11yAuditRule::FocusRoleMismatch),
        unnamed_image: rule(A11yAuditRule::UnnamedImage),
        duplicate_name: rule(A11yAuditRule::DuplicateSiblingName),
        raw_hit_no_focus,
    }
}

fn assert_within(label: &str, got: Counts, budget: Counts) {
    let over: Vec<String> = [
        ("UnnamedControl", got.unnamed_control, budget.unnamed_control),
        ("LabelInNameMismatch", got.label_in_name, budget.label_in_name),
        ("SmallTarget", got.small_target, budget.small_target),
        ("FocusRoleMismatch", got.focus_role, budget.focus_role),
        ("UnnamedImage", got.unnamed_image, budget.unnamed_image),
        ("DuplicateSiblingName", got.duplicate_name, budget.duplicate_name),
        ("raw hit with no focus", got.raw_hit_no_focus, budget.raw_hit_no_focus),
    ]
    .into_iter()
    .filter(|(_, g, b)| g > b)
    .map(|(name, g, b)| format!("{name}: {g} > budget {b}"))
    .collect();
    assert!(
        over.is_empty(),
        "WP-40 a11y budget [{label}] exceeded: {over:?}; all counts {got:?}. \
         Fix the new issue (T-74 helpers), do not raise the budget."
    );
}

const fn budget(
    unnamed_control: usize,
    label_in_name: usize,
    small_target: usize,
    focus_role: usize,
    unnamed_image: usize,
    duplicate_name: usize,
    raw_hit_no_focus: usize,
) -> Counts {
    Counts {
        unnamed_control,
        label_in_name,
        small_target,
        focus_role,
        unnamed_image,
        duplicate_name,
        raw_hit_no_focus,
    }
}

const WIDE: (f32, f32) = (1280.0, 800.0);
const SMALL: (f32, f32) = (800.0, 600.0);

#[test]
fn wp40_a11y_budget_home() {
    assert_within("home 1280x800", measure(View::Home, WIDE), budget(0, 0, 9, 0, 0, 0, 34));
    assert_within("home 800x600", measure(View::Home, SMALL), budget(0, 0, 9, 0, 0, 0, 26));
}

#[test]
fn wp40_a11y_budget_session() {
    assert_within("session 1280x800", measure(View::Session, WIDE), budget(0, 0, 19, 0, 2, 0, 18));
    assert_within("session 800x600", measure(View::Session, SMALL), budget(0, 0, 19, 0, 2, 0, 17));
}

#[test]
fn wp40_a11y_budget_new_session() {
    assert_within(
        "new session 1280x800",
        measure(View::NewSession, WIDE),
        budget(0, 0, 9, 0, 0, 0, 1),
    );
    assert_within(
        "new session 800x600",
        measure(View::NewSession, SMALL),
        budget(0, 0, 9, 0, 0, 0, 1),
    );
}

#[test]
fn wp40_a11y_budget_running_board() {
    assert_within(
        "running board 1280x800",
        measure(View::RunningBoard, WIDE),
        budget(0, 5, 22, 0, 0, 0, 16),
    );
    assert_within(
        "running board 800x600",
        measure(View::RunningBoard, SMALL),
        budget(0, 5, 22, 0, 0, 0, 16),
    );
}
