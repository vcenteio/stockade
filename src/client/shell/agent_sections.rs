//! Sections of the agent panel when it is ordered by urgency.

use super::*;
use crate::config::{AgentPanelScopeConfig, AgentPanelSortConfig};

/// Variants are declared in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum AgentSection {
    NeedsYou,
    Done,
    Working,
    Waiting,
    Idle,
    /// Last known state of a machine that is not connected.
    Offline,
    /// The panel is not split by urgency.
    Unsorted,
}

impl AgentSection {
    pub(super) fn of(agent: &crate::protocol::ClientShellAgent, stale: bool) -> Self {
        use crate::api::schema::AgentStatus;
        if stale {
            return Self::Offline;
        }
        if agent_is_waiting(agent) {
            return Self::Waiting;
        }
        match agent.agent_status {
            AgentStatus::Blocked => Self::NeedsYou,
            AgentStatus::Done => Self::Done,
            AgentStatus::Working => Self::Working,
            AgentStatus::Idle | AgentStatus::Unknown => Self::Idle,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::NeedsYou => "needs you",
            Self::Done => "done",
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Idle => "idle",
            Self::Offline => "offline",
            Self::Unsorted => "agents",
        }
    }

    /// Sections that ask for nothing give each agent a single line.
    fn is_compact(self) -> bool {
        matches!(
            self,
            Self::Working | Self::Waiting | Self::Idle | Self::Offline
        )
    }

    /// Only the sections that ask for attention are coloured.
    fn color(self, palette: &Palette) -> ratatui::style::Color {
        match self {
            Self::NeedsYou => palette.red,
            Self::Done => palette.teal,
            _ => palette.overlay0,
        }
    }
}

/// Where the panel puts one agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AgentPlacement {
    pub(super) section: AgentSection,
    /// Counted in its section but not listed, nor reached by the agent keys.
    pub(super) hidden: bool,
}

impl AgentPlacement {
    pub(super) const UNSORTED: Self = Self {
        section: AgentSection::Unsorted,
        hidden: false,
    };

    pub(super) fn compact(self) -> bool {
        self.section.is_compact()
    }
}

/// What the client chose to list, shared by the panel and the agent keys.
#[derive(Clone, Copy)]
pub(super) struct AgentListOptions {
    pub(super) sort: AgentPanelSortConfig,
    pub(super) scope: AgentPanelScopeConfig,
    pub(super) idle_expanded: bool,
}

impl AgentListOptions {
    /// Plain list for a view set through the API, which already chose agents and order.
    pub(super) fn without_sections(self) -> Self {
        Self {
            sort: match self.sort {
                AgentPanelSortConfig::Urgency => AgentPanelSortConfig::Priority,
                sort => sort,
            },
            ..self
        }
    }

    pub(super) fn place(
        self,
        agent: &crate::protocol::ClientShellAgent,
        focused: bool,
        stale: bool,
    ) -> AgentPlacement {
        if self.sort != AgentPanelSortConfig::Urgency {
            return AgentPlacement::UNSORTED;
        }
        let section = AgentSection::of(agent, stale);
        AgentPlacement {
            section,
            // The agent on screen stays listed, so the panel always shows where you are.
            hidden: section == AgentSection::Idle && !self.idle_expanded && !focused,
        }
    }
}

impl ClientShellConfig {
    pub(super) fn agent_list(&self) -> AgentListOptions {
        AgentListOptions {
            sort: self.agent_panel_sort,
            scope: self.agent_panel_scope,
            idle_expanded: self.idle_agents_expanded,
        }
    }
}

pub(super) enum AgentListItem<T> {
    Section { section: AgentSection, count: usize },
    Agent(T),
}

/// Put a header before each section. `agents` must already be in section order.
pub(super) fn with_section_headers<T>(
    agents: Vec<T>,
    placement: impl Fn(&T) -> AgentPlacement,
) -> Vec<AgentListItem<T>> {
    let sectioned = agents
        .iter()
        .any(|agent| placement(agent).section != AgentSection::Unsorted);
    let mut items = Vec::with_capacity(agents.len());
    let mut header = None;
    for agent in agents {
        let AgentPlacement { section, hidden } = placement(&agent);
        if sectioned && header.is_none_or(|(current, _)| current != section) {
            header = Some((section, items.len()));
            items.push(AgentListItem::Section { section, count: 0 });
        }
        if let Some((_, index)) = header {
            if let AgentListItem::Section { count, .. } = &mut items[index] {
                *count += 1;
            }
        }
        if !hidden {
            items.push(AgentListItem::Agent(agent));
        }
    }
    items
}

pub(super) fn render_section_header(
    buffer: &mut Buffer,
    rect: Rect,
    section: AgentSection,
    count: usize,
    config: &ClientShellConfig,
    hits: &mut ShellHitMap,
) {
    let style = Style::default()
        .fg(section.color(&config.palette))
        .add_modifier(Modifier::BOLD);
    let label = if section == AgentSection::Idle {
        hits.idle_agents_toggle = rect;
        let marker = if config.idle_agents_expanded {
            "▾"
        } else {
            "▸"
        };
        format!(" {marker} {}", section.label())
    } else {
        format!(" {}", section.label())
    };
    let count = count.to_string();
    let count_width = render::display_width(&count).min(rect.width);
    render::put_text(
        buffer,
        rect.x,
        rect.y,
        rect.width.saturating_sub(count_width + 1),
        &label,
        style,
    );
    render::put_text(
        buffer,
        rect.right().saturating_sub(count_width),
        rect.y,
        count_width,
        &count,
        style,
    );
}

/// The narrow sidebar has no headers, so it says how many idle agents it leaves out.
pub(super) fn render_hidden_idle_count(
    buffer: &mut Buffer,
    rect: Rect,
    hidden: usize,
    config: &ClientShellConfig,
    hits: &mut ShellHitMap,
) {
    if hidden == 0 {
        return;
    }
    render::put_text(
        buffer,
        rect.x,
        rect.y,
        rect.width,
        &format!("+{hidden}"),
        Style::default().fg(config.palette.overlay0),
    );
    hits.idle_agents_toggle = rect;
}

impl ClientShellState {
    pub(super) fn toggle_idle_agents(&mut self, outcome: &mut ClientShellInput) {
        self.config.idle_agents_expanded = !self.config.idle_agents_expanded;
        self.persist_chrome_preferences(outcome);
        outcome.repaint = true;
    }
}
