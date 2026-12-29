//! The panel with the steps of one agent's task, where the user changes them for that task.

use std::time::{Duration, Instant};

use super::*;
use crate::api::schema::{
    Method, ResponseResult, StepInfo, StepInfoStatus, StepsAddParams, StepsInfo, StepsStepTarget,
    StepsTarget,
};

/// The agent moves on while the panel is open.
const REFRESH_INTERVAL: Duration = Duration::from_secs(2);
/// When to ask again if no answer comes, for example because the server restarted.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug)]
pub(super) struct ClientStepsOverlay {
    pub(super) endpoint_id: ClientEndpointId,
    pub(super) pane_id: String,
    /// Workspace and agent, for the title.
    pub(super) heading: String,
    /// Missing until the server answers.
    pub(super) info: Option<StepsInfo>,
    /// Name of the selected step, which survives changes to the list.
    pub(super) selected: String,
    pub(super) scroll: usize,
    pub(super) draft: Option<Box<ClientStepDraft>>,
    /// A change was sent and not answered yet.
    pub(super) changing: bool,
    pub(super) error: Option<ClientStepsError>,
    refresh_at: Instant,
}

#[derive(Debug)]
pub(super) struct ClientStepsError {
    pub(super) message: String,
    /// Stays until the user does something else; one from a refresh goes with the next.
    from_change: bool,
}

#[derive(Debug)]
pub(super) struct ClientStepDraft {
    pub(super) name: TextEditor,
    pub(super) details: TextEditor,
    pub(super) in_details: bool,
}

impl ClientStepDraft {
    pub(super) fn field(&mut self) -> &mut TextEditor {
        if self.in_details {
            &mut self.details
        } else {
            &mut self.name
        }
    }
}

impl ClientStepsOverlay {
    pub(super) fn steps(&self) -> &[StepInfo] {
        self.info.as_ref().map_or(&[], |info| &info.steps)
    }

    pub(super) fn selected_index(&self) -> Option<usize> {
        self.steps()
            .iter()
            .position(|step| step.name == self.selected)
    }

    pub(super) fn selected_step(&self) -> Option<&StepInfo> {
        self.steps().get(self.selected_index()?)
    }

    fn select(&mut self, index: usize) {
        if let Some(name) = self.steps().get(index).map(|step| step.name.clone()) {
            if name != self.selected {
                self.selected = name;
                self.scroll = 0;
            }
        }
    }

    fn move_selection(&mut self, delta: isize) {
        let last = self.steps().len().saturating_sub(1);
        let index = self.selected_index().unwrap_or(0);
        self.select(index.saturating_add_signed(delta).min(last));
    }

    fn update(&mut self, info: StepsInfo) {
        self.info = Some(info);
        if self.selected_index().is_none() {
            let steps = self.steps();
            let index = steps
                .iter()
                .position(|step| step.status == StepInfoStatus::Current)
                .unwrap_or(0);
            self.select(index);
        }
    }
}

impl ClientShellState {
    /// Open the panel for the agent in the focused pane.
    pub(super) fn open_focused_agent_steps(&mut self, outcome: &mut ClientShellInput) {
        let pane_id = self
            .snapshot
            .as_deref()
            .and_then(|snapshot| snapshot.focused_pane_id.clone());
        if let Some(pane_id) = pane_id {
            self.open_agent_steps(pane_id, outcome);
        }
    }

    pub(super) fn open_agent_steps(&mut self, pane_id: String, outcome: &mut ClientShellInput) {
        outcome.repaint = true;
        let heading = self.snapshot.as_deref().and_then(|snapshot| {
            let agent = snapshot
                .agents
                .iter()
                .find(|agent| agent.pane_id == pane_id)?;
            let workspace = snapshot
                .workspaces
                .iter()
                .find(|workspace| workspace.workspace_id == agent.workspace_id)?;
            let name = [&agent.display_agent, &agent.name, &agent.agent]
                .into_iter()
                .flatten()
                .next();
            Some(match name {
                Some(name) => format!("{} · {name}", workspace.label),
                None => workspace.label.clone(),
            })
        });
        let Some(heading) = heading else {
            self.set_endpoint_error("There is no agent in this pane.");
            return;
        };
        if self.request_steps(pane_id.clone(), outcome) {
            self.overlay = Some(ClientShellOverlay::Steps(ClientStepsOverlay {
                endpoint_id: self.active_endpoint_id.clone(),
                pane_id,
                heading,
                info: None,
                selected: String::new(),
                scroll: 0,
                draft: None,
                changing: false,
                error: None,
                refresh_at: Instant::now() + ANSWER_TIMEOUT,
            }));
        }
    }

    fn request_steps(&mut self, pane_id: String, outcome: &mut ClientShellInput) -> bool {
        self.push_endpoint_method_with_kind(
            Method::StepsList(StepsTarget {
                pane_id: Some(pane_id.clone()),
                cwd: None,
            }),
            PendingEndpointKind::Steps {
                pane_id,
                change: false,
            },
            outcome,
        )
    }

    /// Ask again now and then, so that an open panel follows the agent.
    pub(crate) fn tick_steps_panel(&mut self, now: Instant, outcome: &mut ClientShellInput) {
        let online = self.endpoint_is_online(&self.active_endpoint_id);
        let Some(ClientShellOverlay::Steps(steps)) = self.overlay.as_mut() else {
            return;
        };
        if steps.endpoint_id != self.active_endpoint_id {
            self.overlay = None;
            outcome.repaint = true;
            return;
        }
        if !online || steps.changing || now < steps.refresh_at {
            return;
        }
        let pane_id = steps.pane_id.clone();
        // The answer brings the next one forward.
        steps.refresh_at = now + ANSWER_TIMEOUT;
        self.request_steps(pane_id, outcome);
    }

    pub(super) fn complete_steps_request(
        &mut self,
        pane_id: &str,
        change: bool,
        result: Result<ResponseResult, ClientShellEndpointError>,
    ) -> bool {
        let Some(ClientShellOverlay::Steps(steps)) = self.overlay.as_mut() else {
            return false;
        };
        if steps.pane_id != pane_id {
            return false;
        }
        steps.refresh_at = Instant::now() + REFRESH_INTERVAL;
        if change {
            steps.changing = false;
        } else if steps.changing {
            // Asked before the change that is still on its way.
            return false;
        }
        match result {
            Ok(ResponseResult::Steps { steps: info }) => {
                if change {
                    if let Some(draft) = steps.draft.take() {
                        steps.selected = draft.name.trim().to_owned();
                    }
                }
                if change || steps.error.as_ref().is_some_and(|error| !error.from_change) {
                    steps.error = None;
                }
                steps.update(info);
            }
            Ok(_) => {
                steps.error = Some(ClientStepsError {
                    message: "the server sent an unexpected answer".into(),
                    from_change: change,
                });
            }
            Err(error) => {
                steps.error = Some(ClientStepsError {
                    message: error.message,
                    from_change: change,
                });
            }
        }
        true
    }

    fn change_steps(&mut self, method: Method, outcome: &mut ClientShellInput) {
        let Some(ClientShellOverlay::Steps(steps)) = self.overlay.as_mut() else {
            return;
        };
        if steps.changing {
            return;
        }
        steps.error = None;
        let pane_id = steps.pane_id.clone();
        let kind = PendingEndpointKind::Steps {
            pane_id,
            change: true,
        };
        let sent = self.push_endpoint_method_with_kind(method, kind, outcome);
        if let Some(ClientShellOverlay::Steps(steps)) = self.overlay.as_mut() {
            steps.changing = sent;
        }
        outcome.repaint = true;
    }

    /// Remove the selected step from the task, or put it back.
    pub(super) fn toggle_selected_step(&mut self, outcome: &mut ClientShellInput) {
        let Some(ClientShellOverlay::Steps(steps)) = self.overlay.as_ref() else {
            return;
        };
        let Some(step) = steps.selected_step() else {
            return;
        };
        let target = StepsStepTarget {
            pane_id: steps.pane_id.clone(),
            step: step.name.clone(),
        };
        let method = if step.status == StepInfoStatus::Removed {
            Method::StepsRestore(target)
        } else {
            Method::StepsRemove(target)
        };
        self.change_steps(method, outcome);
    }

    /// Open the form for a new step, or send it.
    pub(super) fn add_step(&mut self, outcome: &mut ClientShellInput) {
        let Some(ClientShellOverlay::Steps(steps)) = self.overlay.as_mut() else {
            return;
        };
        if steps.steps().is_empty() || steps.changing {
            return;
        }
        outcome.repaint = true;
        let Some(draft) = steps.draft.as_mut() else {
            steps.error = None;
            steps.draft = Some(Box::new(ClientStepDraft {
                name: TextEditor::new("", false),
                details: TextEditor::new("", false),
                in_details: false,
            }));
            return;
        };
        let name = draft.name.trim().to_owned();
        if name.is_empty() {
            draft.in_details = false;
            return;
        }
        let details = Some(draft.details.trim().to_owned()).filter(|text| !text.is_empty());
        let method = Method::StepsAdd(StepsAddParams {
            pane_id: Some(steps.pane_id.clone()),
            cwd: None,
            name,
            details,
            after: steps.selected_step().map(|step| step.name.clone()),
        });
        self.change_steps(method, outcome);
    }

    /// Leave the form, or close the panel.
    pub(super) fn cancel_steps(&mut self, outcome: &mut ClientShellInput) {
        if let Some(ClientShellOverlay::Steps(steps)) = self.overlay.as_mut() {
            if steps.draft.take().is_some() {
                steps.error = None;
            } else {
                self.overlay = None;
            }
            outcome.repaint = true;
        }
    }

    pub(super) fn insert_steps_text(&mut self, text: &str) -> bool {
        match self.overlay.as_mut() {
            Some(ClientShellOverlay::Steps(ClientStepsOverlay {
                draft: Some(draft),
                changing: false,
                ..
            })) => {
                draft.field().insert(text);
                true
            }
            _ => false,
        }
    }

    pub(super) fn route_steps_key(
        &mut self,
        key: &crate::input::TerminalKey,
        outcome: &mut ClientShellInput,
    ) -> bool {
        let max_scroll = self.hits.steps_max_scroll;
        let Some(ClientShellOverlay::Steps(steps)) = self.overlay.as_mut() else {
            return false;
        };
        let (code, modifiers) = crate::config::normalize_key_combo((key.code, key.modifiers));
        outcome.repaint = true;
        if let Some(draft) = steps.draft.as_mut() {
            match code {
                KeyCode::Esc => self.cancel_steps(outcome),
                KeyCode::Enter => self.add_step(outcome),
                KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => {
                    draft.in_details = !draft.in_details;
                }
                _ if !steps.changing => {
                    draft.field().handle_key(key);
                }
                _ => {}
            }
            return true;
        }
        match code {
            KeyCode::Esc => self.cancel_steps(outcome),
            KeyCode::Char('q') if modifiers.is_empty() => self.cancel_steps(outcome),
            KeyCode::Up | KeyCode::Char('k') => steps.move_selection(-1),
            KeyCode::Down | KeyCode::Char('j') => steps.move_selection(1),
            KeyCode::Home => steps.select(0),
            KeyCode::End => steps.select(steps.steps().len().saturating_sub(1)),
            KeyCode::PageUp => steps.scroll = steps.scroll.saturating_sub(3),
            KeyCode::PageDown => steps.scroll = (steps.scroll + 3).min(max_scroll),
            KeyCode::Char('a') if modifiers.is_empty() => self.add_step(outcome),
            KeyCode::Char('d') | KeyCode::Delete if modifiers.is_empty() => {
                self.toggle_selected_step(outcome);
            }
            _ => outcome.repaint = false,
        }
        true
    }

    pub(super) fn route_steps_mouse(
        &mut self,
        kind: crossterm::event::MouseEventKind,
        point: (u16, u16),
        outcome: &mut ClientShellInput,
    ) -> bool {
        use crossterm::event::{MouseButton, MouseEventKind};

        let Some(ClientShellOverlay::Steps(steps)) = self.overlay.as_mut() else {
            return false;
        };
        match kind {
            MouseEventKind::ScrollUp => steps.move_selection(-1),
            MouseEventKind::ScrollDown => steps.move_selection(1),
            MouseEventKind::Down(MouseButton::Left) => {
                let row = self
                    .hits
                    .steps_rows
                    .iter()
                    .find(|(rect, _)| contains(*rect, point))
                    .map(|(_, index)| *index);
                if let Some(index) = row {
                    steps.select(index);
                } else if contains(self.hits.overlay_primary, point) {
                    self.add_step(outcome);
                } else if contains(self.hits.overlay_clear, point) {
                    self.toggle_selected_step(outcome);
                } else if contains(self.hits.overlay_cancel, point) {
                    self.cancel_steps(outcome);
                }
            }
            _ => return true,
        }
        outcome.repaint = true;
        true
    }
}
