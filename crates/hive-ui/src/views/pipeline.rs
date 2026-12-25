//! Pipeline-inside-pi stepper and reviewer verdict banner (plan T18, spec §3 UC-6 mode A).

use hive_pi::pipeline_inside::StepStatus;
use iced::widget::{column, container, row, text};
use iced::{Alignment, Color, Element, Length};

use crate::app::Message;
use crate::i18n;
use crate::pipeline::{PipelineViewModel, StepEntry, VerdictHighlight};

/// Renders the pipeline stepper and the reviewer verdict banner when present.
pub fn view(pipeline: &PipelineViewModel) -> Element<'static, Message> {
    let mut content = column![text(i18n::PIPELINE_TITLE).size(18),]
        .spacing(6)
        .width(Length::Fill);

    for (index, entry) in pipeline.entries().iter().enumerate() {
        content = content.push(step_row(index + 1, entry));
    }

    if let (Some(highlight), Some(label)) = (pipeline.verdict_highlight(), pipeline.verdict_label())
    {
        content = content.push(verdict_banner(highlight, label));
    }

    container(content)
        .width(Length::Fill)
        .padding(8)
        .style(container::bordered_box)
        .into()
}

fn step_row(index: usize, entry: &StepEntry) -> Element<'static, Message> {
    row![
        text(format!("{index}.")).size(13),
        text(entry.label.clone()).size(13),
        status_badge(entry.status),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

fn status_label(status: StepStatus) -> &'static str {
    match status {
        StepStatus::Pending => i18n::PIPELINE_STEP_PENDING,
        StepStatus::Running => i18n::PIPELINE_STEP_RUNNING,
        StepStatus::Done => i18n::PIPELINE_STEP_DONE,
        StepStatus::Failed => i18n::PIPELINE_STEP_FAILED,
    }
}

fn status_color(status: StepStatus) -> Color {
    match status {
        StepStatus::Pending => Color::from_rgb8(0x6b, 0x72, 0x80),
        StepStatus::Running => Color::from_rgb8(0x25, 0x63, 0xeb),
        StepStatus::Done => Color::from_rgb8(0x16, 0xa3, 0x4a),
        StepStatus::Failed => Color::from_rgb8(0xdc, 0x26, 0x26),
    }
}

fn status_badge(status: StepStatus) -> Element<'static, Message> {
    container(text(status_label(status)).size(11))
        .padding([1, 6])
        .style(move |_theme| {
            container::Style::default()
                .background(status_color(status))
                .color(Color::WHITE)
        })
        .into()
}

fn verdict_banner(highlight: VerdictHighlight, label: &'static str) -> Element<'static, Message> {
    let background = match highlight {
        VerdictHighlight::Success => Color::from_rgb8(0x16, 0xa3, 0x4a),
        VerdictHighlight::Warning => Color::from_rgb8(0xd9, 0x77, 0x06),
    };
    container(text(format!("{}: {label}", i18n::PIPELINE_VERDICT_TITLE)).size(13))
        .padding([2, 8])
        .style(move |_theme| {
            container::Style::default()
                .background(background)
                .color(Color::WHITE)
        })
        .into()
}
