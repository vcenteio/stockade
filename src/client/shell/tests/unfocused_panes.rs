use super::agent_scope::{default_config, state};
use super::*;

/// Two panes side by side, each four columns wide; the first has the focus.
fn two_panes() -> PaneSurfaceFrame {
    let mut surface = surface();
    surface.frame = FrameData::from_ratatui_buffer_with_hyperlinks(
        &Buffer::with_lines(["LIVEREST", "PANEPANE"]),
        None,
        &[],
    );
    let mut second = surface.panes[0].clone();
    second.pane_id = "pane_2".into();
    second.rect.x = 4;
    second.inner_rect.x = 4;
    second.focused = false;
    surface.panes.push(second);
    surface
}

/// Which columns of the first surface row are dimmed.
fn dimmed(state: &mut ClientShellState) -> Vec<bool> {
    let frame = state.compose(106, 20).expect("frame").frame;
    let origin = state.hits.panes[0].inner_rect;
    let start = usize::from(origin.y) * usize::from(frame.width) + usize::from(origin.x);
    frame.cells[start..start + 8]
        .iter()
        .map(|cell| cell.modifier & Modifier::DIM.bits() != 0)
        .collect()
}

fn with_surface(surface: PaneSurfaceFrame, dim: bool) -> ClientShellState {
    let mut config = default_config();
    config.dim_unfocused_panes = dim;
    let mut state = state(snapshot(), config);
    state.set_pane_surface(surface);
    state
}

#[test]
fn only_the_unfocused_pane_is_dimmed() {
    let expected = [false, false, false, false, true, true, true, true];
    assert_eq!(dimmed(&mut with_surface(two_panes(), true)), expected);
    assert_eq!(dimmed(&mut with_surface(two_panes(), false)), [false; 8]);
}

#[test]
fn nothing_is_dimmed_when_no_pane_has_the_focus() {
    let mut surface = two_panes();
    surface.panes[0].focused = false;
    assert_eq!(dimmed(&mut with_surface(surface, true)), [false; 8]);
}

#[test]
fn a_patched_row_looks_like_the_composed_one() {
    for (column, pane) in [(0, 0), (4, 1)] {
        let mut state = with_surface(two_panes(), true);
        let before = state.compose(106, 20).expect("frame").frame;
        let surface = two_panes();
        let patch = crate::protocol::PaneSurfacePatch {
            boot_id: "boot-1".into(),
            projection_revision: 1,
            base_surface_revision: 1,
            surface_revision: 2,
            rows: vec![crate::protocol::PaneSurfacePatchRow {
                x: column,
                y: 0,
                cells: surface.frame.cells[8..12].to_vec(),
            }],
            panes: vec![surface.panes[pane].clone()],
            cursor: None,
        };
        let ClientPaneSurfacePatchOutcome::Applied(Some(composed)) =
            state.apply_pane_surface_patch(patch)
        else {
            panic!("the patch must take the fast path");
        };
        let patched = super::super::surface_patch::apply_composed_surface_patch(&before, composed)
            .expect("patch fits");
        let full = state.compose(106, 20).expect("frame").frame;
        assert_eq!(patched.cells, full.cells);
    }
}
