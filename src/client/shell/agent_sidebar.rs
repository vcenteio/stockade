use std::collections::HashMap;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
    widgets::{Paragraph, Widget},
};

use super::agent_sections::{
    render_section_header, with_section_headers, AgentListItem, AgentListOptions, AgentPlacement,
};
use super::*;
use crate::config::AgentPanelScopeConfig;

pub(super) struct AgentRow {
    pub(super) pane_id: String,
    pub(super) mark: (&'static str, ratatui::style::Color),
    pub(super) focused: bool,
    pub(super) rows: Vec<Vec<crate::ui::ResolvedToken>>,
    pub(super) placement: AgentPlacement,
    /// Right side of a single-line row, longest first.
    trailing: Vec<String>,
}

impl AgentRow {
    pub(super) fn placed(mut self, placement: AgentPlacement) -> Self {
        self.placement = placement;
        if placement.compact {
            self.rows.truncate(1);
        }
        self
    }
}

/// Agents in panel order, including those a collapsed section leaves out.
pub(super) fn placed_agent_pane_ids(
    snapshot: &ClientShellSnapshot,
    endpoint_id: &ClientEndpointId,
    options: AgentListOptions<'_>,
) -> Vec<(String, AgentPlacement)> {
    if snapshot.agent_view_label.is_some() {
        return snapshot
            .agent_order
            .iter()
            .filter(|pane_id| {
                snapshot
                    .agents
                    .iter()
                    .any(|agent| agent.pane_id == pane_id.as_str())
            })
            .map(|pane_id| (pane_id.clone(), AgentPlacement::UNSORTED))
            .collect();
    }
    let mut agents = snapshot
        .agents
        .iter()
        .filter(|agent| {
            options.scope == AgentPanelScopeConfig::All
                || snapshot.focused_workspace_id.as_deref() == Some(agent.workspace_id.as_str())
        })
        .map(|agent| {
            (
                agent,
                options.place(endpoint_id, agent, agent.focused, false),
            )
        })
        .collect::<Vec<_>>();
    match options.sort {
        crate::config::AgentPanelSortConfig::Spaces => {}
        crate::config::AgentPanelSortConfig::Priority => agents.sort_by_key(|(agent, _)| {
            (
                std::cmp::Reverse(status_priority(agent.agent_status)),
                std::cmp::Reverse(agent.state_change_seq),
            )
        }),
        crate::config::AgentPanelSortConfig::Urgency => agents.sort_by_key(|(agent, placement)| {
            (placement.section, std::cmp::Reverse(agent.state_change_seq))
        }),
    }
    agents.sort_by_key(|(agent, _)| options.pin_order(endpoint_id, &agent.pane_id));
    agents
        .into_iter()
        .map(|(agent, placement)| (agent.pane_id.clone(), placement))
        .collect()
}

/// Agents the panel lists, in the order the agent keys follow.
pub(super) fn ordered_agent_pane_ids(
    snapshot: &ClientShellSnapshot,
    endpoint_id: &ClientEndpointId,
    options: AgentListOptions<'_>,
) -> Vec<String> {
    placed_agent_pane_ids(snapshot, endpoint_id, options)
        .into_iter()
        .filter(|(_, placement)| !placement.hidden)
        .map(|(pane_id, _)| pane_id)
        .collect()
}

pub(super) fn render_agent_panel(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: &ClientShellSnapshot,
    endpoint_id: &ClientEndpointId,
    config: &ClientShellConfig,
    agent_scroll: &mut usize,
    hits: &mut ShellHitMap,
) {
    if !render_agent_panel_header(
        buffer,
        area,
        snapshot.agent_view_label.as_deref(),
        config,
        hits,
    ) {
        return;
    }

    let rows = with_section_headers(agent_rows(snapshot, endpoint_id, config, None), |row| {
        row.placement
    });
    render_agent_list(
        buffer,
        area,
        &rows,
        empty_agent_panel_message(snapshot.agent_view_label.as_deref(), config),
        config,
        agent_scroll,
        hits,
        |row| row.rows.len(),
        |buffer, rect, row, hits| {
            hits.agents.push((rect, row.pane_id.clone()));
            render_agent_row(buffer, rect, row, config);
        },
    );
}

pub(super) fn render_agent_panel_header(
    buffer: &mut Buffer,
    area: Rect,
    agent_view_label: Option<&str>,
    config: &ClientShellConfig,
    hits: &mut ShellHitMap,
) -> bool {
    if area.height == 0 {
        return false;
    }
    put_text(
        buffer,
        area.x,
        area.y,
        area.width,
        &"─".repeat(area.width as usize),
        Style::default().fg(config.palette.surface_dim),
    );
    if area.height < 2 {
        return false;
    }
    let sort_label = agent_view_label.unwrap_or(match config.agent_panel_sort {
        crate::config::AgentPanelSortConfig::Spaces => "grouped",
        crate::config::AgentPanelSortConfig::Priority => "priority",
        crate::config::AgentPanelSortConfig::Urgency => "urgency",
    });
    let sort_width = display_width(sort_label).min(area.width as usize) as u16;
    let sort_rect = Rect::new(
        area.right().saturating_sub(sort_width),
        area.y + 1,
        sort_width,
        1,
    );
    hits.agent_sort_toggle = if config.mouse_capture && agent_view_label.is_none() {
        sort_rect
    } else {
        Rect::default()
    };
    render_agent_scope(
        buffer,
        Rect::new(area.x, area.y + 1, area.width - sort_width, 1),
        agent_view_label.is_none(),
        config,
        hits,
    );
    put_text(
        buffer,
        sort_rect.x,
        sort_rect.y,
        sort_rect.width,
        sort_label,
        Style::default()
            .fg(if agent_view_label.is_some() {
                config.palette.accent
            } else {
                config.palette.overlay0
            })
            .add_modifier(Modifier::BOLD),
    );
    true
}

/// Panel title, which also shows and toggles whether other spaces are listed.
fn render_agent_scope(
    buffer: &mut Buffer,
    area: Rect,
    selectable: bool,
    config: &ClientShellConfig,
    hits: &mut ShellHitMap,
) {
    const TITLE: &str = " agents";
    let scoped = selectable && config.agent_panel_scope == AgentPanelScopeConfig::Current;
    let title = Style::default().add_modifier(Modifier::BOLD);
    let scope = match config.agent_panel_scope {
        AgentPanelScopeConfig::All => " · all",
        AgentPanelScopeConfig::Current => " · space",
    };
    let title_width = display_width(TITLE);
    let full_width = title_width + display_width(scope);
    // Leave a blank column before the sort label; a narrow panel keeps the colour only.
    let shows_scope = selectable && full_width < area.width as usize;
    let color = |active: bool| {
        if active {
            config.palette.accent
        } else {
            config.palette.overlay0
        }
    };
    put_text(
        buffer,
        area.x,
        area.y,
        area.width,
        TITLE,
        title.fg(color(scoped && !shows_scope)),
    );
    if shows_scope {
        put_text(
            buffer,
            area.x + title_width as u16,
            area.y,
            area.width - title_width as u16,
            scope,
            title.fg(color(scoped)),
        );
    }
    hits.agent_scope_toggle = if config.mouse_capture && selectable {
        let width = if shows_scope { full_width } else { title_width };
        Rect::new(area.x, area.y, (width as u16).min(area.width), 1)
    } else {
        Rect::default()
    };
}

pub(super) fn empty_agent_panel_message(
    agent_view_label: Option<&str>,
    config: &ClientShellConfig,
) -> Option<&'static str> {
    if agent_view_label.is_some() {
        Some(" no matching agents")
    } else if config.agent_panel_scope == AgentPanelScopeConfig::Current {
        Some(" no agents in this space")
    } else {
        None
    }
}

impl ClientShellState {
    pub(super) fn toggle_agent_panel_scope(&mut self, outcome: &mut ClientShellInput) {
        self.config.agent_panel_scope = self.config.agent_panel_scope.toggled();
        self.agent_panel_scope_manual = true;
        self.agent_scroll = 0;
        self.persist_chrome_preferences(outcome);
        outcome.repaint = true;
    }
}

pub(super) fn render_agent_list<T>(
    buffer: &mut Buffer,
    area: Rect,
    rows: &[AgentListItem<T>],
    empty_message: Option<&str>,
    config: &ClientShellConfig,
    agent_scroll: &mut usize,
    hits: &mut ShellHitMap,
    row_lines: impl Fn(&T) -> usize,
    mut render_row: impl FnMut(&mut Buffer, Rect, &T, &mut ShellHitMap),
) {
    let body = Rect::new(
        area.x,
        area.y.saturating_add(3),
        area.width,
        area.height.saturating_sub(3),
    );
    hits.agent_body = body;
    if body.is_empty() || rows.is_empty() {
        *agent_scroll = 0;
        if let Some(message) = empty_message.filter(|_| !body.is_empty()) {
            put_text(
                buffer,
                body.x,
                body.y,
                body.width,
                message,
                Style::default()
                    .fg(config.palette.overlay0)
                    .add_modifier(Modifier::DIM),
            );
        }
        return;
    }

    let (row_heights, gaps) = agent_list_geometry(rows, row_lines, config);
    let metrics =
        super::scroll::list_scroll_metrics(&row_heights, &gaps, body.height, *agent_scroll);
    hits.agent_max_scroll = metrics.max_offset_from_bottom;
    hits.agent_scroll_metrics = Some(metrics);
    *agent_scroll = metrics
        .max_offset_from_bottom
        .saturating_sub(metrics.offset_from_bottom);
    let show_scrollbar = metrics.max_offset_from_bottom > 0 && body.width > 1;
    let content_width = body.width.saturating_sub(u16::from(show_scrollbar));
    let mut y = body.y;
    for (index, row) in rows.iter().enumerate().skip(*agent_scroll) {
        let height = row_heights[index].min(body.height);
        if y.saturating_add(height) > body.bottom() {
            break;
        }
        let rect = Rect::new(body.x, y, content_width, height);
        match row {
            AgentListItem::Section { section, count } => {
                render_section_header(buffer, rect, *section, *count, config, hits)
            }
            AgentListItem::Agent(row) => render_row(buffer, rect, row, hits),
        }
        y = y.saturating_add(height).saturating_add(gaps[index]);
    }

    if show_scrollbar {
        let track = Rect::new(body.right().saturating_sub(1), body.y, 1, body.height);
        hits.agent_scrollbar = track;
        super::scroll::render_list_scrollbar(buffer, track, metrics, &config.palette);
    }
}

/// Height of each item and the gap after it. Headers stay next to their first agent.
pub(super) fn agent_list_geometry<T>(
    rows: &[AgentListItem<T>],
    row_lines: impl Fn(&T) -> usize,
    config: &ClientShellConfig,
) -> (Vec<u16>, Vec<u16>) {
    rows.iter()
        .enumerate()
        .map(|(index, row)| match row {
            AgentListItem::Section { .. } => (1, 0),
            AgentListItem::Agent(row) => (
                row_lines(row).max(1).min(u16::MAX as usize) as u16,
                if index + 1 < rows.len() {
                    config.agents.row_gap
                } else {
                    0
                },
            ),
        })
        .unzip()
}

pub(super) fn agent_rows(
    snapshot: &ClientShellSnapshot,
    endpoint_id: &ClientEndpointId,
    config: &ClientShellConfig,
    machine: Option<&str>,
) -> Vec<AgentRow> {
    placed_agent_pane_ids(snapshot, endpoint_id, config.agent_list())
        .into_iter()
        .filter_map(|(pane_id, placement)| {
            Some(agent_row(snapshot, &pane_id, config, machine)?.placed(placement))
        })
        .collect()
}

pub(super) fn agent_row(
    snapshot: &ClientShellSnapshot,
    pane_id: &str,
    config: &ClientShellConfig,
    machine: Option<&str>,
) -> Option<AgentRow> {
    let agent = snapshot
        .agents
        .iter()
        .find(|agent| agent.pane_id == pane_id)?;
    let workspace = snapshot
        .workspaces
        .iter()
        .find(|workspace| workspace.workspace_id == agent.workspace_id)?;
    let tab = snapshot.tabs.iter().find(|tab| tab.tab_id == agent.tab_id);
    let pane = snapshot
        .panes
        .iter()
        .find(|pane| pane.pane_id == agent.pane_id);
    let tab_count = snapshot
        .tabs
        .iter()
        .filter(|candidate| candidate.workspace_id == agent.workspace_id)
        .count();
    let tab_label = tab
        .filter(|tab| tab_count > 1 || tab.custom_label)
        .map(|tab| tab.label.as_str());
    let agent_label = agent
        .display_agent
        .as_deref()
        .or(agent.name.as_deref())
        .or(agent.agent.as_deref())
        .or(agent.title.as_deref());
    let labels = agent
        .state_labels
        .iter()
        .cloned()
        .collect::<HashMap<_, _>>();
    let tokens = agent.tokens.iter().cloned().collect::<HashMap<_, _>>();
    let state_text = labels
        .get(status_text(agent.agent_status))
        .map(String::as_str)
        .unwrap_or_else(|| {
            if agent_is_waiting(agent) {
                "waiting"
            } else {
                sidebar_status_text(agent.agent_status)
            }
        });
    let jobs = match agent.background_jobs.running {
        0 => None,
        1 => Some("1 job".to_owned()),
        running => Some(format!("{running} jobs")),
    };
    let canonical_agent = agent
        .agent
        .as_deref()
        .and_then(crate::detect::parse_agent_label);
    let state_age = agent
        .state_changed_unix_ms
        .map(|changed| super::agent_age::label(changed, crate::time::unix_ms()));
    let shown_age = state_age
        .clone()
        .filter(|_| config.agents.shows_state_age());
    let step = agent.step.as_ref().map(|step| {
        (
            format!("{}/{}", step.position, step.total),
            step.name.as_str(),
        )
    });
    let rows = crate::ui::sidebar_agent_rows(
        &config.agents,
        crate::ui::AgentTokenContext {
            machine,
            workspace: &workspace.label,
            tab: tab_label,
            pane: agent
                .title
                .as_deref()
                .or_else(|| pane.and_then(|pane| pane.label.as_deref())),
            agent_label,
            step: step
                .as_ref()
                .map(|(position, name)| (position.as_str(), *name)),
            jobs: jobs.as_deref(),
            state_age: state_age.as_deref(),
            terminal_title: agent.terminal_title.as_deref(),
            terminal_title_stripped: agent.terminal_title_stripped.as_deref(),
            canonical_agent,
            tokens: &tokens,
        },
        state_text,
    );
    Some(AgentRow {
        pane_id: agent.pane_id.clone(),
        mark: agent_status_mark(agent, config),
        focused: agent.focused,
        rows,
        placement: AgentPlacement::UNSORTED,
        trailing: match step.filter(|_| config.agents.shows_step()) {
            Some((position, name)) => {
                compact_trailing([format!("{position} {name}"), position], shown_age)
            }
            None => compact_trailing(
                jobs.filter(|_| agent_is_waiting(agent))
                    .or_else(|| agent_label.map(str::to_owned)),
                shown_age,
            ),
        },
    })
}

/// What a single-line row can show on its right side, the most complete first: each of the
/// `details` with the age, then the age alone.
fn compact_trailing(details: impl IntoIterator<Item = String>, age: Option<String>) -> Vec<String> {
    let suffix = age
        .as_ref()
        .map(|age| format!(" {age}"))
        .unwrap_or_default();
    details
        .into_iter()
        .map(|detail| detail + &suffix)
        .chain(age)
        .collect()
}

/// Draw the right side of a single-line row and return the columns it took: the most complete
/// text that leaves room for the row's name, or else the shortest.
fn render_compact_trailing(
    buffer: &mut Buffer,
    rect: Rect,
    row: &AgentRow,
    row_style: Style,
    config: &ClientShellConfig,
) -> u16 {
    let name_width = 1 + row.rows.first().map_or(0, |tokens| {
        crate::ui::resolved_token_spans(
            tokens,
            (row.mark.0, Style::default()),
            Style::default(),
            Style::default(),
            Style::default(),
            Style::default(),
            &config.palette,
            rect.width.saturating_sub(1) as usize,
        )
        .iter()
        .map(|span| display_width(&span.content))
        .sum::<usize>()
    });
    let fits = |text: &&String| name_width + 1 + display_width(text) <= rect.width as usize;
    let shortest = row.trailing.last().filter(|_| row.trailing.len() > 1);
    let Some(text) = row.trailing.iter().find(fits).or(shortest) else {
        return 0;
    };
    let width = (display_width(text) as u16).min(rect.width);
    Paragraph::new(Line::styled(
        text.clone(),
        Style::default().fg(config.palette.overlay0),
    ))
    .style(row_style)
    .render(
        Rect::new(rect.right().saturating_sub(width), rect.y, width, 1),
        buffer,
    );
    width + 1
}

pub(super) fn render_agent_row(
    buffer: &mut Buffer,
    rect: Rect,
    row: &AgentRow,
    config: &ClientShellConfig,
) {
    let palette = &config.palette;
    let row_style = if row.focused {
        Style::default().bg(palette.active_row_bg)
    } else {
        Style::default()
    };
    let name_style = if row.focused {
        Style::default()
            .fg(palette.text)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(palette.subtext0)
            .add_modifier(Modifier::BOLD)
    };
    let status_style = Style::default().fg(row.mark.1);
    let secondary = Style::default().fg(palette.overlay0);
    let icon = (row.mark.0, status_style);
    let rows = if row.rows.is_empty() {
        vec![vec![crate::ui::ResolvedToken {
            kind: crate::ui::ResolvedTokenKind::StateIcon,
            style: Default::default(),
        }]]
    } else {
        row.rows.clone()
    };
    let reserved = if row.placement.compact {
        buffer.set_style(rect, row_style);
        render_compact_trailing(buffer, rect, row, row_style, config)
    } else {
        0
    };
    let width = rect.width.saturating_sub(reserved);
    for (index, tokens) in rows.iter().take(rect.height as usize).enumerate() {
        let indent = if index == 0 { 1 } else { 3 };
        let mut spans = vec![ratatui::text::Span::raw(" ".repeat(indent))];
        spans.extend(crate::ui::resolved_token_spans(
            tokens,
            icon,
            status_style,
            name_style,
            secondary,
            secondary,
            palette,
            width.saturating_sub(indent as u16) as usize,
        ));
        Paragraph::new(Line::from(spans))
            .style(row_style)
            .render(Rect::new(rect.x, rect.y + index as u16, width, 1), buffer);
    }
}

fn put_text(buffer: &mut Buffer, x: u16, y: u16, width: u16, text: &str, style: Style) {
    for (offset, character) in text.chars().take(width as usize).enumerate() {
        if let Some(cell) = buffer.cell_mut((x + offset as u16, y)) {
            cell.set_char(character).set_style(style);
        }
    }
}

fn display_width(text: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(text)
}

fn sidebar_status_text(status: crate::api::schema::AgentStatus) -> &'static str {
    use crate::api::schema::AgentStatus;
    match status {
        AgentStatus::Blocked => "blocked",
        AgentStatus::Done => "done",
        AgentStatus::Working => "working",
        AgentStatus::Idle | AgentStatus::Unknown => "idle",
    }
}
