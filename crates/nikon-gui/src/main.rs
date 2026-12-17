use iced::widget::{Column, button, column, text};
use nikon_app::App;

#[derive(Debug, Clone)]
enum Message {
    Refresh,
}

#[derive(Default)]
struct State {
    lines: Vec<String>,
}

fn update(state: &mut State, message: Message) {
    match message {
        Message::Refresh => {
            let app = App::default();
            state.lines = app.info().unwrap_or_else(|error| vec![error.to_string()]);
        }
    }
}

fn view(state: &State) -> Column<'_, Message> {
    let entries = state
        .lines
        .iter()
        .map(|line| text(line).into())
        .collect::<Vec<_>>();
    column![
        text("Nikon Service Tool"),
        button("Refresh").on_press(Message::Refresh)
    ]
    .push(Column::with_children(entries))
}

fn main() -> iced::Result {
    iced::run(update, view)
}
