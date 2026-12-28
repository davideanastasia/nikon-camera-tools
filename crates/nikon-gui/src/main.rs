// SPDX-License-Identifier: MIT OR Apache-2.0

use std::path::Path;

use iced::widget::{Column, button, column, text};
use nikon_app::{App, Command};
use nikon_models::ProfileRegistry;

/// Every command with a GUI counterpart. The parity test below fails CI
/// if a `nikon_app::Command` variant has no entry here.
#[cfg_attr(not(test), allow(dead_code))]
const GUI_COMMANDS: &[Command] = &[Command::Info, Command::DumpAll { out: None }];

#[derive(Debug, Clone)]
enum Message {
    Refresh,
    DumpAll,
}

#[derive(Default)]
struct State {
    lines: Vec<String>,
}

fn load_app() -> Result<App, String> {
    ProfileRegistry::load_dir(Path::new("profiles"))
        .map(App::new)
        .map_err(|error| error.to_string())
}

fn run(command: Command, state: &mut State) {
    state.lines = match load_app() {
        Ok(app) => app
            .execute(command)
            .unwrap_or_else(|error| vec![error.to_string()]),
        Err(error) => vec![format!("failed to load profiles: {error}")],
    };
}

fn update(state: &mut State, message: Message) {
    match message {
        Message::Refresh => run(Command::Info, state),
        Message::DumpAll => run(Command::DumpAll { out: None }, state),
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
        button("Refresh").on_press(Message::Refresh),
        button("Dump All").on_press(Message::DumpAll)
    ]
    .push(Column::with_children(entries))
}

fn main() -> iced::Result {
    iced::run(update, view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gui_covers_every_command() {
        let mut registered: Vec<&Command> = GUI_COMMANDS.iter().collect();
        let mut all = App::commands();
        registered.sort_by_key(|command| format!("{command:?}"));
        all.sort_by_key(|command| format!("{command:?}"));
        assert_eq!(
            registered.len(),
            all.len(),
            "GUI_COMMANDS out of sync with nikon_app::Command"
        );
        for (left, right) in registered.iter().zip(all.iter()) {
            assert_eq!(*left, right);
        }
    }
}
