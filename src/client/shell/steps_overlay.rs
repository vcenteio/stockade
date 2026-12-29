use super::*;
use crate::api::schema::{StepInfo, StepInfoStatus};
use crate::client::shell::steps_panel::ClientStepsOverlay;

const WIDTH: u16 = 66;
/// Room for the form, which takes the place of the instructions.
const MIN_DETAILS: u16 = 4;
const MAX_DETAILS: u16 = 10;
/// Title, file, two lines around the list, message and buttons.
const FIXED_ROWS: u16 = 6;

pub(super) fn render_steps_overlay(
    b: &mut Buffer,
    panel_state: &ClientStepsOverlay,
    p: &Palette,
) -> Option<OverlayRender> {
    let text_width = WIDTH
        .min(b.area.width.saturating_sub(4))
        .saturating_sub(4)
        .max(1);
    let lines = detail_lines(panel_state.selected_step(), text_width as usize);
    let details_height = (lines.len() as u16).clamp(MIN_DETAILS, MAX_DETAILS);
    let rows = (panel_state.steps().len() as u16).max(1);
    let popup = popup(b.area, WIDTH, rows + details_height + FIXED_ROWS + 2)?;
    let inner = panel(b, popup, p.accent, p.panel_bg)?;
    let base = Style::default().fg(p.text).bg(p.panel_bg);
    let quiet = Style::default().fg(p.overlay0).bg(p.panel_bg);

    put_text(
        b,
        inner.x,
        inner.y,
        inner.width,
        &format!(" steps · {}", panel_state.heading),
        base.add_modifier(Modifier::BOLD),
    );
    put_text(
        b,
        inner.x,
        inner.y + 1,
        inner.width,
        &format!(" {}", subtitle(panel_state)),
        quiet,
    );

    // A small terminal keeps the list and gives up instructions first.
    let room = inner.height.saturating_sub(FIXED_ROWS);
    let details_height = details_height.min(room.saturating_sub(rows.min(room / 2)));
    let list = Rect::new(inner.x, inner.y + 3, inner.width, room - details_height);
    let divider = "─".repeat(inner.width as usize);
    let line = Style::default().fg(p.surface1).bg(p.panel_bg);
    put_text(b, inner.x, inner.y + 2, inner.width, &divider, line);
    put_text(b, inner.x, list.bottom(), inner.width, &divider, line);

    let steps_rows = render_list(b, list, panel_state, p);
    let details = Rect::new(
        inner.x + 1,
        list.bottom() + 1,
        text_width.min(inner.width.saturating_sub(1)),
        details_height,
    );
    let mut cursor = None;
    let mut max_scroll = 0;
    if let Some(draft) = &panel_state.draft {
        for (offset, label, editor, focused) in [
            (0, "new step", &draft.name, !draft.in_details),
            (
                2,
                "instructions (optional)",
                &draft.details,
                draft.in_details,
            ),
        ] {
            if offset + 1 >= details.height {
                break;
            }
            put_text(
                b,
                details.x,
                details.y + offset,
                details.width,
                label,
                quiet,
            );
            let input = Rect::new(details.x, details.y + offset + 1, details.width, 1);
            let style = Style::default().fg(p.text).bg(p.surface0);
            b.set_style(input, style);
            let position = text_editor::render(b, input, editor, style);
            if focused {
                cursor = position;
            }
        }
    } else {
        max_scroll = lines.len().saturating_sub(details.height as usize);
        let visible = lines
            .iter()
            .skip(panel_state.scroll.min(max_scroll))
            .take(details.height as usize);
        for (y, text) in (details.y..).zip(visible) {
            put_text(b, details.x, y, details.width, text, base);
        }
    }

    let message = Rect::new(inner.x, inner.bottom().saturating_sub(2), inner.width, 1);
    if let Some(error) = &panel_state.error {
        let style = Style::default().fg(p.red).bg(p.panel_bg);
        put_text(
            b,
            message.x,
            message.y,
            message.width,
            &format!(" {}", error.message),
            style,
        );
    } else if panel_state.changing {
        let style = Style::default().fg(p.accent).bg(p.panel_bg);
        put_text(b, message.x, message.y, message.width, " saving…", style);
    } else if max_scroll > 0 {
        put_text(
            b,
            message.x,
            message.y,
            message.width,
            " pgup/pgdn scroll",
            quiet,
        );
    }

    let removed = panel_state
        .selected_step()
        .is_some_and(|step| step.status == StepInfoStatus::Removed);
    let labels = match (&panel_state.draft, removed) {
        (Some(_), _) => [" ↵ add ", " tab next field ", " esc cancel "],
        (None, true) => [" a add after ", " d put back ", " esc close "],
        (None, false) => [" a add after ", " d remove ", " esc close "],
    };
    let widths = labels.map(display_width);
    let buttons = row(inner, &widths, 2, inner.height.saturating_sub(1));
    let [primary, toggle, cancel] = buttons.as_slice() else {
        return None;
    };
    let plain = Style::default()
        .fg(p.text)
        .bg(p.surface0)
        .add_modifier(Modifier::BOLD);
    let strong = Style::default()
        .fg(p.accent_foreground())
        .bg(p.accent)
        .add_modifier(Modifier::BOLD);
    let has_steps = !panel_state.steps().is_empty();
    if has_steps {
        button(b, *primary, labels[0], strong);
        button(b, *toggle, labels[1], plain);
    }
    button(b, *cancel, labels[2], plain);
    let hit = |rect: Rect, active: bool| if active { rect } else { Rect::default() };
    Some(OverlayRender {
        area: popup,
        primary: hit(*primary, has_steps),
        clear: hit(*toggle, has_steps && panel_state.draft.is_none()),
        cancel: *cancel,
        steps_rows,
        steps_max_scroll: max_scroll,
        cursor: cursor.filter(|_| !panel_state.changing),
        ..OverlayRender::default()
    })
}

fn subtitle(panel_state: &ClientStepsOverlay) -> String {
    let Some(info) = &panel_state.info else {
        return "loading…".into();
    };
    match (&info.task, &info.file) {
        (Some(task), _) if task.title.is_some() => task.title.clone().unwrap_or_default(),
        (Some(task), Some(file)) if task.started_unix_ms.is_some() => file.clone(),
        (_, Some(file)) => format!("not started · {file}"),
        _ => "this project has no STEPS.md".into(),
    }
}

fn render_list(
    b: &mut Buffer,
    area: Rect,
    panel_state: &ClientStepsOverlay,
    p: &Palette,
) -> Vec<(Rect, usize)> {
    let steps = panel_state.steps();
    let height = area.height as usize;
    let selected = panel_state.selected_index();
    let start = selected
        .unwrap_or(0)
        .saturating_sub(height.saturating_sub(1))
        .min(steps.len().saturating_sub(height));
    let mut hits = Vec::new();
    for (y, (index, step)) in (area.y..area.bottom()).zip(steps.iter().enumerate().skip(start)) {
        let rect = Rect::new(area.x, y, area.width, 1);
        hits.push((rect, index));
        let (mark, color) = match step.status {
            StepInfoStatus::Done => ("✓", p.green),
            StepInfoStatus::Current => ("●", p.accent),
            StepInfoStatus::Pending | StepInfoStatus::Unknown => ("○", p.overlay0),
            StepInfoStatus::Skipped => ("-", p.overlay0),
            StepInfoStatus::Removed => ("×", p.overlay0),
        };
        let background = if selected == Some(index) {
            p.surface0
        } else {
            p.panel_bg
        };
        let style = Style::default().bg(background);
        b.set_style(rect, style);
        put_text(b, rect.x + 1, y, 1, mark, style.fg(color));
        let name_style = match step.status {
            StepInfoStatus::Current => style.fg(p.text).add_modifier(Modifier::BOLD),
            StepInfoStatus::Removed => style.fg(p.overlay0).add_modifier(Modifier::CROSSED_OUT),
            StepInfoStatus::Skipped => style.fg(p.overlay0),
            _ => style.fg(p.text),
        };
        let note = note(step);
        let note_width = display_width(&note);
        let room = rect.width.saturating_sub(note_width + 5);
        put_text(b, rect.x + 3, y, room, &step.name, name_style);
        put_text(
            b,
            rect.right().saturating_sub(note_width + 1),
            y,
            note_width,
            &note,
            style.fg(p.overlay0),
        );
    }
    hits
}

/// The right side of a row: what is special about the step and the time spent in it.
fn note(step: &StepInfo) -> String {
    let kind = match step.status {
        StepInfoStatus::Removed => "removed",
        StepInfoStatus::Skipped => "skipped",
        _ if step.added => "this task only",
        _ => "",
    };
    let time = (step.spent_ms > 0 || step.status == StepInfoStatus::Current)
        .then(|| crate::client::shell::agent_age::label(0, step.spent_ms));
    [Some(kind.to_owned()).filter(|kind| !kind.is_empty()), time]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

fn detail_lines(step: Option<&StepInfo>, width: usize) -> Vec<String> {
    let Some(step) = step else {
        return Vec::new();
    };
    let reason = step
        .reason
        .as_deref()
        .map(|text| format!("Skipped: {text}"));
    let mut lines: Vec<_> = reason.iter().flat_map(|text| wrap(text, width)).collect();
    if !step.details.is_empty() {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.extend(wrap(&step.details, width));
    }
    if lines.is_empty() {
        lines.push("No instructions for this step.".into());
    }
    lines
}

/// Break `text` at spaces into lines of at most `width` columns, keeping its own line breaks
/// and indentation. A word that is too long for a line is cut.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for source in text.lines() {
        let source = source.replace('\t', "    ");
        let mut line = String::new();
        let mut used = 0;
        for word in source.split_inclusive(' ') {
            if used > 0 && used + word.trim_end().width() > width {
                lines.push(std::mem::take(&mut line).trim_end().to_owned());
                used = 0;
            }
            for character in word.chars() {
                let columns = unicode_width::UnicodeWidthChar::width(character).unwrap_or(0);
                if used + columns > width {
                    if character == ' ' {
                        continue;
                    }
                    lines.push(std::mem::take(&mut line));
                    used = 0;
                }
                line.push(character);
                used += columns;
            }
        }
        lines.push(line.trim_end().to_owned());
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::wrap;

    #[test]
    fn text_wraps_at_words_and_keeps_its_own_lines() {
        assert_eq!(
            wrap("Run the tests\n\n- one two\nabcdefghijk", 9),
            ["Run the", "tests", "", "- one two", "abcdefghi", "jk"]
        );
        assert_eq!(wrap("日本語 です", 6), ["日本語", "です"]);
    }
}
