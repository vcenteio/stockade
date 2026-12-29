//! Sections of the agent panel when it is ordered by urgency.

use super::*;
use crate::config::{AgentPanelScopeConfig, AgentPanelSortConfig};

/// Variants are declared in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum AgentSection {
    Pinned,
    NeedsYou,
    Done,
    Working,
    Waiting,
    Idle,
    /// Last known state of a machine that is not connected.
    Offline,
    /// The panel is not split by urgency. Only pinned agents are set apart.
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
            Self::Pinned => "pinned",
            Self::NeedsYou => "needs you",
            Self::Done => "done",
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Idle => "idle",
            Self::Offline => "offline",
            Self::Unsorted => "others",
        }
    }

    /// Sections that ask for nothing give each agent a single line.
    fn is_compact(self) -> bool {
        matches!(
            self,
            Self::Pinned | Self::Working | Self::Waiting | Self::Idle | Self::Offline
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

/// An agent kept at the top of the panel, known by the pane it runs in. Pane ids are saved
/// with the session and not reused, so a pin survives a server restart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AgentPin {
    pub(super) endpoint_id: ClientEndpointId,
    pub(super) pane_id: String,
}

impl AgentPin {
    pub(super) fn from_preference(saved: preferences::ClientPinnedAgent) -> Option<Self> {
        let endpoint_id = match saved.profile_id {
            None => ClientEndpointId::Local,
            Some(id) => ClientEndpointId::Ssh(crate::client::endpoint::ProfileId::parse(id).ok()?),
        };
        Some(Self {
            endpoint_id,
            pane_id: saved.pane_id,
        })
    }

    pub(super) fn to_preference(&self) -> preferences::ClientPinnedAgent {
        preferences::ClientPinnedAgent {
            profile_id: match &self.endpoint_id {
                ClientEndpointId::Local => None,
                ClientEndpointId::Ssh(id) => Some(id.to_string()),
            },
            pane_id: self.pane_id.clone(),
        }
    }
}

/// Where the panel puts one agent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AgentPlacement {
    pub(super) section: AgentSection,
    /// Counted in its section but not listed, nor reached by the agent keys.
    pub(super) hidden: bool,
    /// Drawn on a single line.
    pub(super) compact: bool,
}

impl AgentPlacement {
    pub(super) const UNSORTED: Self = Self {
        section: AgentSection::Unsorted,
        hidden: false,
        compact: false,
    };
}

/// What the client chose to list, shared by the panel and the agent keys.
#[derive(Clone, Copy)]
pub(super) struct AgentListOptions<'a> {
    pub(super) sort: AgentPanelSortConfig,
    pub(super) scope: AgentPanelScopeConfig,
    pub(super) idle_expanded: bool,
    pub(super) pins: &'a [AgentPin],
}

impl AgentListOptions<'_> {
    /// Plain list for a view set through the API, which already chose agents and order.
    pub(super) fn without_sections(self) -> Self {
        Self {
            sort: match self.sort {
                AgentPanelSortConfig::Urgency => AgentPanelSortConfig::Priority,
                sort => sort,
            },
            pins: &[],
            ..self
        }
    }

    pub(super) fn place(
        self,
        endpoint_id: &ClientEndpointId,
        agent: &crate::protocol::ClientShellAgent,
        focused: bool,
        stale: bool,
    ) -> AgentPlacement {
        let by_urgency = self.sort == AgentPanelSortConfig::Urgency;
        if self.pin_order(endpoint_id, &agent.pane_id) < self.pins.len() {
            return AgentPlacement {
                section: AgentSection::Pinned,
                hidden: false,
                compact: by_urgency,
            };
        }
        if !by_urgency {
            return AgentPlacement::UNSORTED;
        }
        let section = AgentSection::of(agent, stale);
        AgentPlacement {
            section,
            // The agent on screen stays listed, so the panel always shows where you are.
            hidden: section == AgentSection::Idle && !self.idle_expanded && !focused,
            compact: section.is_compact(),
        }
    }

    /// Position among the pinned agents; every other agent sorts after them.
    pub(super) fn pin_order(self, endpoint_id: &ClientEndpointId, pane_id: &str) -> usize {
        self.pins
            .iter()
            .position(|pin| pin.pane_id == pane_id && &pin.endpoint_id == endpoint_id)
            .unwrap_or(self.pins.len())
    }
}

impl ClientShellConfig {
    pub(super) fn agent_list(&self) -> AgentListOptions<'_> {
        AgentListOptions {
            sort: self.agent_panel_sort,
            scope: self.agent_panel_scope,
            idle_expanded: self.idle_agents_expanded,
            pins: &self.agent_pins,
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
        let AgentPlacement {
            section, hidden, ..
        } = placement(&agent);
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

    pub(super) fn toggle_agent_pin(
        &mut self,
        endpoint_id: ClientEndpointId,
        pane_id: String,
        outcome: &mut ClientShellInput,
    ) {
        let pin = AgentPin {
            endpoint_id,
            pane_id,
        };
        let pins = &mut self.config.agent_pins;
        if let Some(index) = pins.iter().position(|existing| existing == &pin) {
            pins.remove(index);
        } else {
            pins.push(pin);
        }
        // Forget panes that were closed. A machine without a snapshot may still have its own.
        let endpoints = &self.endpoints;
        self.config.agent_pins.retain(|pin| {
            endpoints
                .iter()
                .find(|endpoint| endpoint.endpoint_id == pin.endpoint_id)
                .and_then(|endpoint| endpoint.snapshot.as_deref())
                .is_none_or(|snapshot| {
                    snapshot
                        .panes
                        .iter()
                        .any(|pane| pane.pane_id == pin.pane_id)
                })
        });
        self.persist_chrome_preferences(outcome);
        outcome.repaint = true;
    }

    /// Pin or unpin the agent in the focused pane.
    pub(super) fn toggle_focused_agent_pin(&mut self, outcome: &mut ClientShellInput) {
        let pane_id = self.snapshot.as_deref().and_then(|snapshot| {
            let focused = snapshot.focused_pane_id.as_deref()?;
            snapshot
                .agents
                .iter()
                .any(|agent| agent.pane_id == focused)
                .then(|| focused.to_owned())
        });
        if let Some(pane_id) = pane_id {
            self.toggle_agent_pin(self.active_endpoint_id.clone(), pane_id, outcome);
        }
    }

    /// Open the menu of the listed agent at `point`.
    pub(super) fn open_agent_context_menu(&mut self, point: (u16, u16)) -> bool {
        let local = self
            .hits
            .agents
            .iter()
            .find(|(rect, _)| contains(*rect, point))
            .map(|(_, pane_id)| (self.active_endpoint_id.clone(), pane_id.clone()));
        let Some((endpoint_id, pane_id)) = local.or_else(|| {
            self.hits
                .endpoint_agents
                .iter()
                .find(|(rect, _, _)| contains(*rect, point))
                .map(|(_, endpoint_id, pane_id)| (endpoint_id.clone(), pane_id.clone()))
        }) else {
            return false;
        };
        // A view set through the API has its own order, so pins do not show in it.
        if self
            .snapshot
            .as_deref()
            .is_some_and(|snapshot| snapshot.agent_view_label.is_some())
        {
            return false;
        }
        let options = self.config.agent_list();
        let pinned = options.pin_order(&endpoint_id, &pane_id) < options.pins.len();
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Agent {
                shows_steps: endpoint_id == self.active_endpoint_id,
                endpoint_id,
                pane_id,
                pinned,
            },
            x: point.0,
            y: point.1,
            highlighted: 0,
        }));
        true
    }
}
