//! Dimming of the panes that do not have the focus.

use super::*;
use crate::protocol::{PaneSurfaceFrame, PaneSurfacePatchRow, SurfaceRect};

fn contains_cell(rect: SurfaceRect, x: u16, y: u16) -> bool {
    x >= rect.x
        && y >= rect.y
        && x < rect.x.saturating_add(rect.width)
        && y < rect.y.saturating_add(rect.height)
}

/// Contents of the panes to dim. None when no pane has the focus, because then every one
/// of them would fade.
fn unfocused_contents(surface: &PaneSurfaceFrame) -> impl Iterator<Item = SurfaceRect> + '_ {
    let any_focused = surface.panes.iter().any(|pane| pane.focused);
    surface
        .panes
        .iter()
        .filter(move |pane| any_focused && !pane.focused)
        .map(|pane| pane.inner_rect)
}

fn dim(cells: &mut [crate::protocol::CellData]) {
    for cell in cells {
        cell.modifier |= Modifier::DIM.bits();
    }
}

/// Dim the unfocused panes of a surface already copied to `area` of `target`.
pub(super) fn dim_composed(target: &mut FrameData, surface: &PaneSurfaceFrame, area: Rect) {
    for rect in unfocused_contents(surface) {
        let left = area.x.saturating_add(rect.x);
        let right = left
            .saturating_add(rect.width)
            .min(area.right())
            .min(target.width);
        let top = area.y.saturating_add(rect.y);
        let bottom = top
            .saturating_add(rect.height)
            .min(area.bottom())
            .min(target.height);
        for y in top..bottom {
            let start = usize::from(y) * usize::from(target.width);
            if let Some(cells) = target
                .cells
                .get_mut(start + usize::from(left)..start + usize::from(right))
            {
                dim(cells);
            }
        }
    }
}

/// Same for one row of a surface patch, still in surface coordinates.
pub(super) fn dim_patch_row(row: &mut PaneSurfacePatchRow, surface: &PaneSurfaceFrame) {
    if unfocused_contents(surface).any(|rect| contains_cell(rect, row.x, row.y)) {
        dim(&mut row.cells);
    }
}
