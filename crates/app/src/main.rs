use std::io::Write;
use std::path::PathBuf;

use zeststepper::app::{App, Options};
use zeststepper::remote;

const HELP: &str = "Usage: zeststepper [--no-audio] [PROJECT]
       zeststepper do COMMAND

  PROJECT      a .zeststep project or a .mid file to open
  --no-audio   run without a sound card
  do COMMAND   send a command to the ZestStepper that is running
  do list      list the commands
  --version    print the version";

fn main() -> iced::Result {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn,wgpu_core=error,wgpu_hal=error"))
        .init();
    let given: Vec<String> = std::env::args().skip(1).collect();
    if given.first().is_some_and(|a| a == "do") {
        match given.get(1).map(String::as_str) {
            None | Some("list") => {
                let list: String = remote::commands().map(|(id, name)| format!("{id:14} {name}\n")).collect();
                let _ = std::io::stdout().write_all(list.as_bytes());
            }
            Some(command) => {
                if let Err(message) = remote::ask(&remote::socket(), command) {
                    eprintln!("{message}");
                    std::process::exit(1);
                }
            }
        }
        return Ok(());
    }
    let mut options = Options::default();
    for argument in given {
        match argument.as_str() {
            "--no-audio" => options.silent = true,
            "--version" => {
                println!("zeststepper {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            other if other.starts_with('-') => {
                eprintln!("Unknown option {other}\n\n{HELP}");
                std::process::exit(2);
            }
            path => options.open = Some(std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path))),
        }
    }
    let boot = move || {
        let (mut app, task) = App::boot(options.clone());
        let windows = app.open_windows();
        (app, iced::Task::batch([windows, task]))
    };
    iced::daemon(boot, App::update, App::window_view)
        .title(App::window_title)
        .theme(|_: &App, _: iced::window::Id| zeststepper::theme::iced_theme())
        .subscription(App::subscription)
        .scale_factor(|app, _| app.settings.scale)
        .antialiasing(true)
        .run()
}
