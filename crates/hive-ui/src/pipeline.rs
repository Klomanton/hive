//! Pipeline-inside-pi view model: stepper entries and verdict highlighting (plan T18,
//! spec §3 UC-6 mode A).

use hive_pi::pipeline_inside::{PipelineRun, StepStatus, Verdict};

use crate::i18n;

/// One step shown in the pipeline stepper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepEntry {
    pub label: String,
    pub status: StepStatus,
}

/// Visual emphasis of the reviewer verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerdictHighlight {
    /// `VERDICT: APPROVE`.
    Success,
    /// `VERDICT: REQUEST_CHANGES`.
    Warning,
}

/// View model for a pipeline-inside-pi session.
#[derive(Debug, Clone, Default)]
pub struct PipelineViewModel {
    entries: Vec<StepEntry>,
    verdict: Option<Verdict>,
}

impl PipelineViewModel {
    /// Builds the view model from a reconstructed pipeline run.
    pub fn from_run(run: &PipelineRun) -> Self {
        let entries = run
            .steps
            .iter()
            .enumerate()
            .map(|(index, step)| StepEntry {
                label: step_label(step, index),
                status: step.status,
            })
            .collect();
        Self {
            entries,
            verdict: run.verdict,
        }
    }

    /// Stepper entries in step order; labels come from the step title or agent when available.
    pub fn entries(&self) -> Vec<StepEntry> {
        self.entries.clone()
    }

    /// Highlight for the reviewer verdict: `Approve` is success, `RequestChanges` is warning.
    pub fn verdict_highlight(&self) -> Option<VerdictHighlight> {
        match self.verdict {
            Some(Verdict::Approve) => Some(VerdictHighlight::Success),
            Some(Verdict::RequestChanges) => Some(VerdictHighlight::Warning),
            None => None,
        }
    }

    /// Display label for the reviewer verdict (`APPROVE` / `REQUEST_CHANGES`), if any.
    pub fn verdict_label(&self) -> Option<&'static str> {
        match self.verdict {
            Some(Verdict::Approve) => Some(i18n::PIPELINE_VERDICT_APPROVE),
            Some(Verdict::RequestChanges) => Some(i18n::PIPELINE_VERDICT_REQUEST_CHANGES),
            None => None,
        }
    }
}

fn step_label(step: &hive_pi::pipeline_inside::PipelineStep, index: usize) -> String {
    if let Some(title) = step
        .title
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return title.to_owned();
    }
    if let Some(agent) = step
        .agent
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return agent.to_owned();
    }
    format!("{} {}", i18n::PIPELINE_STEP_FALLBACK_PREFIX, index + 1)
}
