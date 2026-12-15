use hive_pi::{parse_record, Event, Record};
use hive_testkit::{pi_fixture, read_lines};
use hive_ui::chat::ChatModel;
use hive_ui::theme::{theme, Appearance};
use hive_ui::views::chat as chat_view;
use iced::advanced::widget::Tree;
use iced::Theme;

fn fixture_events(name: &str) -> Vec<Event> {
    read_lines(pi_fixture(name))
        .expect("read fixture")
        .into_iter()
        .map(|line| match parse_record(&line).expect("parse record") {
            Record::Event(event) => event,
            other => panic!("expected event record, got {other:?}"),
        })
        .collect()
}

fn count_nodes(tree: &Tree) -> usize {
    1 + tree.children.iter().map(count_nodes).sum::<usize>()
}

fn render_nodes(model: &ChatModel, input: &str) -> usize {
    let theme = theme(Appearance::Dark);
    let element = chat_view::view(model, input, &theme);
    let tree = Tree::new(&element);
    count_nodes(&tree)
}

/// T9 acceptance: headless Iced materializes the chat view for the basic run fixture.
#[test]
fn chat_view_renders_basic_run_fixture() {
    let mut model = ChatModel::new();
    model.set_model("qwen-token-plan-individual/deepseek-v4.1-flash-1017");
    model.set_thinking_level("high");
    for event in fixture_events("basic_run") {
        model.apply_event(&event);
    }

    assert!(render_nodes(&model, "next prompt") > 0);
}

/// T9 acceptance: headless Iced materializes the chat view with inline code markdown.
#[test]
fn chat_view_renders_inline_code_fixture() {
    let mut model = ChatModel::new();
    for event in fixture_events("inline_code") {
        model.apply_event(&event);
    }

    assert!(render_nodes(&model, "") > 0);
}

/// T9 acceptance: an image content part renders a placeholder marker without panicking.
#[test]
fn chat_view_renders_image_content_placeholder() {
    let mut model = ChatModel::new();
    model.apply_event(&Event::MessageEnd {
        message: serde_json::json!({
            "role": "user",
            "content": [
                {"type": "text", "text": "Look at this"},
                {"type": "image", "data": "aGVsbG8=", "mimeType": "image/png"}
            ]
        }),
    });

    let text = &model.messages()[0].text;
    assert!(text.contains("Look at this"));
    assert!(text.contains("[image]"));
    let theme: Theme = theme(Appearance::Dark);
    let element = chat_view::view(&model, "", &theme);
    let tree = Tree::new(&element);
    assert!(count_nodes(&tree) > 0);
}
