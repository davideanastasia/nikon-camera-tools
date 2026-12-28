// SPDX-License-Identifier: MIT OR Apache-2.0

use std::path::Path;

use iced::widget::{button, column, container, text};
use iced::{Color, Element, Task};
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
    /// Blocking command finished (success carries the raw output lines).
    Loaded(Result<Vec<String>, String>),
}

/// One connected body, parsed from `nikon-app::info` output.
#[derive(Debug, Default, PartialEq)]
struct DeviceView {
    /// USB location line, e.g. `bus 1 device 1 pid 0x1111`.
    bus_line: String,
    model: Option<String>,
    version: Option<String>,
    serial: Option<String>,
    profile_line: Option<String>,
    match_exact: bool,
    match_seen: bool,
    warnings: Vec<String>,
    counters: Vec<(String, String)>,
    stamps: Vec<(String, String)>,
    /// Lines that belong to no known group (forward compatibility).
    other: Vec<String>,
}

#[derive(Debug, Default)]
struct State {
    devices: Vec<DeviceView>,
    errors: Vec<String>,
    busy: bool,
}

fn load_app() -> Result<App, String> {
    ProfileRegistry::load_dir(Path::new("profiles"))
        .map(App::new)
        .map_err(|error| error.to_string())
}

/// Runs a blocking command on a worker thread so the UI never freezes.
/// (USB sessions can stall for seconds; the GUI must stay responsive.)
fn run_blocking(command: Command) -> Task<Message> {
    Task::perform(
        async move {
            match load_app() {
                Ok(app) => Message::Loaded(app.execute(command).map_err(|error| error.to_string())),
                Err(error) => Message::Loaded(Err(format!("failed to load profiles: {error}"))),
            }
        },
        |message| message,
    )
}

/// Turns a raw `info` line into a labelled `key: value` counter/stamp pair.
fn parse_pair(content: &str) -> Option<(String, String)> {
    let (key, value) = content.split_once(':')?;
    Some((key.trim().to_owned(), value.trim().to_owned()))
}

fn parse_devices(lines: &[String]) -> (Vec<DeviceView>, Vec<String>) {
    let mut devices = Vec::new();
    let mut errors = Vec::new();
    let mut current: Option<DeviceView> = None;

    for line in lines {
        let body = line.trim_start();
        let indented = line.starts_with(' ') || line.starts_with('\t');
        match () {
            _ if body.starts_with("failed to load profiles") || body.starts_with("io error") => {
                errors.push(body.to_owned());
            }
            _ if body.starts_with("bus ") => {
                if let Some(device) = current.take() {
                    devices.push(device);
                }
                current = Some(DeviceView {
                    bus_line: body.to_owned(),
                    ..DeviceView::default()
                });
            }
            // Top-level `profile <model> ... pids [...]` lines end a device block.
            _ if !indented && body.starts_with("profile ") && body.contains(" pids ") => {
                if let Some(device) = current.take() {
                    devices.push(device);
                }
            }
            _ if !indented => {
                if let Some(device) = current.take() {
                    devices.push(device);
                }
                errors.push(body.to_owned());
            }
            _ => {
                let Some(device) = current.as_mut() else {
                    errors.push(body.to_owned());
                    continue;
                };
                if let Some(rest) = body.strip_prefix("device model=") {
                    let mut parts = rest.split(" version=");
                    device.model = parts
                        .next()
                        .map(|value| value.trim().trim_matches('"').to_owned());
                    let tail = parts.next().unwrap_or_default();
                    let mut fields = tail.split(" serial=");
                    device.version = fields
                        .next()
                        .map(|value| value.trim().trim_matches('"').to_owned());
                    device.serial = fields
                        .next()
                        .map(|value| value.trim().trim_matches('"').to_owned());
                } else if body.starts_with("profile ") {
                    device.profile_line = Some(body.to_owned());
                    device.match_seen = true;
                    device.match_exact = body.contains("match Exact");
                } else if body.starts_with("match ") {
                    device.match_seen = true;
                    device.match_exact = body.contains("Exact");
                } else if body.starts_with("shutter count:") || body.starts_with("error events:") {
                    device
                        .counters
                        .push(parse_pair(body.trim_start()).expect("split after prefix"));
                } else if body.starts_with("event stamp:") || body.starts_with("timestamp:") {
                    device
                        .stamps
                        .push(parse_pair(body.trim_start()).expect("split after prefix"));
                } else if body.starts_with("warning:") {
                    device
                        .warnings
                        .push(body.trim_start_matches("warning:").trim().to_owned());
                } else {
                    device.other.push(body.to_owned());
                }
            }
        }
    }
    if let Some(device) = current.take() {
        devices.push(device);
    }
    (devices, errors)
}

fn labelled(label: &str, value: &str) -> Element<'static, Message> {
    text(format!("{label}: {value}")).into()
}

fn section(
    title: &'static str,
    children: Vec<Element<'static, Message>>,
) -> Element<'static, Message> {
    let mut section = column![text(title).size(16)].spacing(2);
    for child in children {
        section = section.push(child);
    }
    container(section)
        .padding(8)
        .style(|_| container::Style {
            background: Some(iced::Background::Color(Color::from_rgb(0.14, 0.14, 0.14))),
            border: iced::Border {
                radius: 4.0.into(),
                width: 1.0,
                color: Color::from_rgb(0.35, 0.35, 0.35),
            },
            ..container::Style::default()
        })
        .into()
}

fn device_view(device: &DeviceView) -> Element<'static, Message> {
    let mut identity = vec![text(device.bus_line.clone()).into()];
    if let Some(model) = &device.model {
        identity.push(labelled("model", model));
    }
    if let Some(version) = &device.version {
        identity.push(labelled("firmware", version));
    }
    if let Some(serial) = &device.serial {
        identity.push(labelled("serial", serial));
    }
    let match_line = match (device.match_seen, device.match_exact) {
        (true, true) => Some(labelled("profile match", "Exact")),
        (true, false) => Some(labelled("profile match", "PID only")),
        (false, _) => None,
    };
    if let Some(line) = match_line {
        identity.push(line);
    }
    for warning in &device.warnings {
        identity.push(
            text(format!("warning: {warning}"))
                .color(Color::from_rgb(0.9, 0.7, 0.2))
                .into(),
        );
    }

    let mut counters: Vec<Element<'static, Message>> = device
        .counters
        .iter()
        .map(|(key, value)| labelled(key, value))
        .collect();
    if counters.is_empty() {
        counters.push(text("no counters reported for this body").into());
    }
    let mut stamps: Vec<Element<'static, Message>> = device
        .stamps
        .iter()
        .map(|(key, value)| labelled(key, value))
        .collect();
    if stamps.is_empty() {
        stamps.push(text("no stamps reported for this body").into());
    }
    let others: Vec<Element<'static, Message>> = device
        .other
        .iter()
        .map(|line| text(line.clone()).into())
        .collect();

    let mut page = column![section("Identity", identity)].spacing(8);
    page = page.push(section("Counters", counters));
    if !device.stamps.is_empty() {
        page = page.push(section("Stamps", stamps));
    }
    if !others.is_empty() {
        page = page.push(section("Other", others));
    }
    page.into()
}

fn update(state: &mut State, message: Message) -> Task<Message> {
    match message {
        Message::Refresh => {
            if state.busy {
                return Task::none();
            }
            state.busy = true;
            state.errors.clear();
            run_blocking(Command::Info)
        }
        Message::DumpAll => {
            if state.busy {
                return Task::none();
            }
            state.busy = true;
            state.errors.clear();
            run_blocking(Command::DumpAll { out: None })
        }
        Message::Loaded(result) => {
            state.busy = false;
            match result {
                Ok(lines) => {
                    let (devices, errors) = parse_devices(&lines);
                    state.devices = devices;
                    state.errors = errors;
                }
                Err(error) => {
                    state.devices.clear();
                    state.errors = vec![error];
                }
            }
            Task::none()
        }
    }
}

fn view(state: &State) -> Element<'_, Message> {
    let mut page = column![
        text("Nikon Service Tool").size(22),
        button("Refresh").on_press(Message::Refresh),
        button("Dump All").on_press(Message::DumpAll),
    ]
    .spacing(10);

    if state.busy {
        page = page.push(text("Scanning… (USB reads can take a few seconds)"));
    }

    for device in &state.devices {
        page = page.push(device_view(device));
    }
    for error in &state.errors {
        page = page.push(text(error.clone()).color(Color::from_rgb(0.9, 0.3, 0.3)));
    }
    if !state.busy && state.devices.is_empty() && state.errors.is_empty() {
        page = page.push(text("Press Refresh to scan for connected bodies."));
    }
    container(page).padding(12).into()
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

    fn sample_lines() -> Vec<String> {
        vec![
            "bus 1 device 1 pid 0x1111".to_owned(),
            "  device model=\"CAM-A\" version=\"V1.00\" serial=\"7420218\"".to_owned(),
            "  profile CAM-A firmware 1.00 match PidOnly writes_allowed=false".to_owned(),
            "  warning: reported firmware \"V1.00\" does not match profile firmware \"1.00\""
                .to_owned(),
            "  shutter count: 36668".to_owned(),
            "  error events: 0".to_owned(),
            "  event stamp: 00000000".to_owned(),
            "profile CAM-A firmware 1.00 pids [4369]".to_owned(),
            "profile CAM-B firmware 2.00 pids [4394]".to_owned(),
        ]
    }

    #[test]
    fn parse_devices_groups_indented_lines() {
        let (devices, errors) = parse_devices(&sample_lines());
        assert_eq!(devices.len(), 1, "devices: {devices:?}");
        assert_eq!(errors.len(), 0, "errors: {errors:?}");
        let device = &devices[0];
        assert_eq!(device.bus_line, "bus 1 device 1 pid 0x1111");
        assert_eq!(device.model.as_deref(), Some("CAM-A"));
        assert_eq!(device.version.as_deref(), Some("V1.00"));
        assert_eq!(device.serial.as_deref(), Some("7420218"));
        assert!(device.match_seen);
        assert!(!device.match_exact);
        assert_eq!(
            device.profile_line.as_deref(),
            Some("profile CAM-A firmware 1.00 match PidOnly writes_allowed=false")
        );
        assert_eq!(
            device.warnings,
            ["reported firmware \"V1.00\" does not match profile firmware \"1.00\""]
        );
        assert_eq!(
            device.counters,
            [
                ("shutter count".to_owned(), "36668".to_owned()),
                ("error events".to_owned(), "0".to_owned())
            ]
        );
        assert_eq!(
            device.stamps,
            [("event stamp".to_owned(), "00000000".to_owned())]
        );
    }

    #[test]
    fn parse_devices_treats_top_level_lines_as_errors() {
        let lines = vec![
            "no profile matches the connected body".to_owned(),
            "bus 1 device 1 pid 0x1111".to_owned(),
        ];
        let (devices, errors) = parse_devices(&lines);
        assert_eq!(devices.len(), 1);
        assert_eq!(errors.len(), 1);
    }
}
