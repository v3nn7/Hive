// SPDX-License-Identifier: MPL-2.0
//! Autonomous AFK Improve Loop state machine for Hive AI (`Single` and `Swarm`).

/// Goal strategy for follow-up loop iterations.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoopGoalMode {
    /// Fix compiler/test errors and warnings only.
    Stabilize,
    /// Fix errors plus review edge cases, add tests, refactor, and expand functionality.
    #[default]
    ExpandAndPolish,
}

impl LoopGoalMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stabilize => "Stabilize",
            Self::ExpandAndPolish => "Expand & Polish",
        }
    }

    pub fn phase_label(self, has_errors: bool) -> &'static str {
        if has_errors {
            "Fixing diagnostics..."
        } else {
            match self {
                Self::Stabilize => "Verifying clean build...",
                Self::ExpandAndPolish => "Expanding & polishing...",
            }
        }
    }
}

/// Termination condition evaluated after each loop iteration completes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoopStopCondition {
    /// Keep iterating until the user clicks `Stop Loop` (or hits finite `max_iterations`).
    #[default]
    ManualStop,
    /// Halt automatically when `Stabilize` mode reaches 0 errors and 0 warnings.
    StopOnClean,
}

impl LoopStopCondition {
    pub fn label(self) -> &'static str {
        match self {
            Self::ManualStop => "Manual Stop (Run ∞)",
            Self::StopOnClean => "Stop on clean build + tests",
        }
    }
}

/// User configuration for the Improve Loop popover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopConfig {
    pub enabled: bool,
    /// `None` means unlimited (`∞`). Presets: `Some(3)`, `Some(5)`, `Some(10)`, `None`.
    pub max_iterations: Option<u32>,
    pub goal_mode: LoopGoalMode,
    pub stop_condition: LoopStopCondition,
}

impl Default for LoopConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            max_iterations: None, // ∞ unlimited by default
            goal_mode: LoopGoalMode::ExpandAndPolish,
            stop_condition: LoopStopCondition::ManualStop,
        }
    }
}

impl LoopConfig {
    pub fn max_iterations_label(&self) -> String {
        match self.max_iterations {
            None => "∞".to_string(),
            Some(n) => n.to_string(),
        }
    }
}

/// Summary card shown when an Improve Loop finishes or is stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoopSummary {
    pub iterations_completed: u32,
    pub errors_fixed: u32,
    pub files_touched: usize,
    pub stopped_reason: String,
}

/// Decision produced by [`LoopState::after_iteration`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoopDecision {
    Continue { next_prompt: String, phase: String },
    Stop(LoopSummary),
}

/// Runtime state of the Improve Loop.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LoopState {
    pub config: LoopConfig,
    pub popover_open: bool,
    pub running: bool,
    pub paused_for_confirm: bool,
    pub iteration: u32,
    pub phase: String,
    pub base_prompt: String,
    pub errors_fixed: u32,
    pub last_error_count: Option<u32>,
    pub files_touched: usize,
    pub summary: Option<LoopSummary>,
}

impl LoopState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn toggle_enabled(&mut self) {
        self.config.enabled = !self.config.enabled;
    }

    pub fn toggle_popover(&mut self) {
        self.popover_open = !self.popover_open;
    }

    pub fn set_max_iterations(&mut self, max_iterations: Option<u32>) {
        self.config.max_iterations = max_iterations;
    }

    pub fn set_goal_mode(&mut self, mode: LoopGoalMode) {
        self.config.goal_mode = mode;
    }

    pub fn set_stop_condition(&mut self, condition: LoopStopCondition) {
        self.config.stop_condition = condition;
    }

    /// Starts Iteration #1 for `prompt`.
    pub fn start(&mut self, prompt: impl Into<String>) {
        self.running = true;
        self.paused_for_confirm = false;
        self.iteration = 1;
        self.phase = "Running initial prompt...".to_string();
        self.base_prompt = prompt.into();
        self.errors_fixed = 0;
        self.last_error_count = None;
        self.files_touched = 0;
        self.summary = None;
    }

    /// Cleanly pauses the loop when Turbo Mode is off and a destructive command awaits confirmation.
    pub fn pause_for_confirmation(&mut self, reason: &str) {
        if self.running {
            self.paused_for_confirm = true;
            self.phase = format!("Paused for confirmation: {reason}");
        }
    }

    /// Manually stops the running loop and returns its summary card data.
    pub fn stop_manual(&mut self) -> LoopSummary {
        let summary = LoopSummary {
            iterations_completed: self.iteration,
            errors_fixed: self.errors_fixed,
            files_touched: self.files_touched,
            stopped_reason: "Stopped by user".to_string(),
        };
        self.running = false;
        self.paused_for_confirm = false;
        self.phase.clear();
        self.summary = Some(summary.clone());
        summary
    }

    /// Evaluates stop conditions after an iteration finishes and produces the next prompt or summary.
    pub fn after_iteration(
        &mut self,
        diagnostics: &str,
        error_count: u32,
        warning_count: u32,
        git_diff_stat: &str,
    ) -> LoopDecision {
        if !self.running {
            return LoopDecision::Stop(self.summary.clone().unwrap_or(LoopSummary {
                iterations_completed: self.iteration,
                errors_fixed: self.errors_fixed,
                files_touched: self.files_touched,
                stopped_reason: "Stopped".to_string(),
            }));
        }

        if let Some(prev) = self.last_error_count
            && error_count < prev
        {
            self.errors_fixed = self.errors_fixed.saturating_add(prev - error_count);
        }
        self.last_error_count = Some(error_count);
        self.files_touched = count_diff_files(git_diff_stat);

        // Finite cap check (`None` = unlimited ∞).
        if let Some(max) = self.config.max_iterations
            && self.iteration >= max
        {
            let summary = LoopSummary {
                iterations_completed: self.iteration,
                errors_fixed: self.errors_fixed,
                files_touched: self.files_touched,
                stopped_reason: format!("Reached max iterations ({max})"),
            };
            self.running = false;
            self.phase.clear();
            self.summary = Some(summary.clone());
            return LoopDecision::Stop(summary);
        }

        // Stop on clean build + tests when in Stabilize mode.
        if self.config.stop_condition == LoopStopCondition::StopOnClean
            && self.config.goal_mode == LoopGoalMode::Stabilize
            && error_count == 0
            && warning_count == 0
        {
            let summary = LoopSummary {
                iterations_completed: self.iteration,
                errors_fixed: self.errors_fixed,
                files_touched: self.files_touched,
                stopped_reason: "Clean build + tests".to_string(),
            };
            self.running = false;
            self.phase.clear();
            self.summary = Some(summary.clone());
            return LoopDecision::Stop(summary);
        }

        self.iteration = self.iteration.saturating_add(1);
        let phase = self
            .config
            .goal_mode
            .phase_label(error_count > 0 || warning_count > 0)
            .to_string();
        self.phase = phase.clone();

        let next_prompt = build_followup_prompt(
            self.iteration,
            self.config.goal_mode,
            &self.base_prompt,
            diagnostics,
            error_count,
            warning_count,
            git_diff_stat,
        );

        LoopDecision::Continue { next_prompt, phase }
    }
}

/// Builds the self-improvement follow-up prompt for `iteration`.
pub fn build_followup_prompt(
    iteration: u32,
    goal_mode: LoopGoalMode,
    base_prompt: &str,
    diagnostics: &str,
    error_count: u32,
    warning_count: u32,
    git_diff_stat: &str,
) -> String {
    let diag_block = if diagnostics.trim().is_empty() {
        format!("{error_count} errors, {warning_count} warnings")
    } else {
        diagnostics.trim().to_string()
    };
    let diff_block = if git_diff_stat.trim().is_empty() {
        "(no git diff stats)".to_string()
    } else {
        git_diff_stat.trim().to_string()
    };
    let mode_instruction = match goal_mode {
        LoopGoalMode::Stabilize => {
            "Focus strictly on fixing any active compiler/test errors and warnings, then re-verify."
        }
        LoopGoalMode::ExpandAndPolish => {
            "Fix any errors/warnings first, then review what you built, identify the highest-value improvement / missing edge case / test / refactor, implement it cleanly, and re-verify with diagnostics/tests."
        }
    };

    format!(
        "Iteration #{iteration} (Improve Loop — {})\n\nOriginal goal:\n{base_prompt}\n\nDiagnostics ({error_count} errors, {warning_count} warnings):\n{diag_block}\n\nRecent git diff --stat:\n{diff_block}\n\nInstructions:\n{mode_instruction}",
        goal_mode.label()
    )
}

fn count_diff_files(git_diff_stat: &str) -> usize {
    git_diff_stat
        .lines()
        .filter(|line| line.contains('|'))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlimited_loop_keeps_running_past_presets() {
        let mut loop_state = LoopState::new();
        loop_state.set_max_iterations(None);
        loop_state.set_goal_mode(LoopGoalMode::ExpandAndPolish);
        loop_state.set_stop_condition(LoopStopCondition::ManualStop);
        loop_state.start("Polish editor");

        for expected_next in 2..=15 {
            match loop_state.after_iteration("ok", 0, 0, " src/lib.rs | 4 ++--\n") {
                LoopDecision::Continue { next_prompt, phase } => {
                    assert_eq!(loop_state.iteration, expected_next);
                    assert!(next_prompt.contains(&format!("Iteration #{expected_next}")));
                    assert_eq!(phase, "Expanding & polishing...");
                }
                LoopDecision::Stop(summary) => panic!("unexpected stop: {summary:?}"),
            }
        }
        assert_eq!(loop_state.files_touched, 1);
    }

    #[test]
    fn finite_cap_stops_cleanly_with_summary() {
        let mut loop_state = LoopState::new();
        loop_state.set_max_iterations(Some(3));
        loop_state.start("Fix build");

        assert!(matches!(
            loop_state.after_iteration("2 errors", 2, 0, "a.rs | 1 +\n"),
            LoopDecision::Continue { .. }
        ));
        assert!(matches!(
            loop_state.after_iteration("1 error", 1, 0, "a.rs | 2 +-\nb.rs | 1 +\n"),
            LoopDecision::Continue { .. }
        ));
        match loop_state.after_iteration("0 errors", 0, 0, "a.rs | 2 +-\nb.rs | 1 +\n") {
            LoopDecision::Stop(summary) => {
                assert_eq!(summary.iterations_completed, 3);
                assert_eq!(summary.errors_fixed, 2);
                assert_eq!(summary.files_touched, 2);
                assert!(summary.stopped_reason.contains('3'));
            }
            LoopDecision::Continue { .. } => panic!("expected stop at cap 3"),
        }
        assert!(!loop_state.running);
    }

    #[test]
    fn stop_on_clean_halts_only_in_stabilize_with_zero_issues() {
        let mut loop_state = LoopState::new();
        loop_state.set_goal_mode(LoopGoalMode::Stabilize);
        loop_state.set_stop_condition(LoopStopCondition::StopOnClean);
        loop_state.start("Stabilize workspace");

        assert!(matches!(
            loop_state.after_iteration("1 warning", 0, 1, ""),
            LoopDecision::Continue { .. }
        ));
        match loop_state.after_iteration("clean", 0, 0, "main.rs | 1 +\n") {
            LoopDecision::Stop(summary) => {
                assert_eq!(summary.stopped_reason, "Clean build + tests");
                assert_eq!(summary.iterations_completed, 2);
            }
            LoopDecision::Continue { .. } => panic!("expected clean stop"),
        }
    }

    #[test]
    fn manual_stop_returns_summary() {
        let mut loop_state = LoopState::new();
        loop_state.start("Refactor");
        let _ = loop_state.after_iteration("err", 3, 0, "lib.rs | 5 +++--\n");
        let _ = loop_state.after_iteration("err", 1, 0, "lib.rs | 6 +++---\n");
        let summary = loop_state.stop_manual();
        assert!(!loop_state.running);
        assert_eq!(summary.iterations_completed, 3);
        assert_eq!(summary.errors_fixed, 2);
        assert_eq!(summary.files_touched, 1);
        assert_eq!(summary.stopped_reason, "Stopped by user");
    }
}
