//! Pipeline-inside-pi view model: stepper entries and verdict highlighting (plan T18,
//! spec §3 UC-6 mode A).

use hive_pi::pipeline_inside::{PipelineRun, StepStatus};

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
pub struct PipelineViewModel;

impl PipelineViewModel {
    /// Builds the view model from a reconstructed pipeline run.
    pub fn from_run(_run: &PipelineRun) -> Self {
        todo!("T18: build the pipeline view model from a run")
    }

    /// Stepper entries in step order; labels come from the step title or agent when available.
    pub fn entries(&self) -> Vec<StepEntry> {
        todo!("T18: return the stepper entries")
    }

    /// Highlight for the reviewer verdict: `Approve` is success, `RequestChanges` is warning.
    pub fn verdict_highlight(&self) -> Option<VerdictHighlight> {
        todo!("T18: map the reviewer verdict to a highlight")
    }

    /// Display label for the reviewer verdict (`APPROVE` / `REQUEST_CHANGES`), if any.
    pub fn verdict_label(&self) -> Option<&'static str> {
        todo!("T18: return the display label of the reviewer verdict")
    }
}
