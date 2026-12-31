use clap::{Parser, Subcommand};

mod answer;
mod capture;
mod model;
mod store;

/// See what you worked on, and what your AI agents did without you.
#[derive(Parser)]
#[command(
    name = "ionic",
    version,
    arg_required_else_help = false,
    args_conflicts_with_subcommands = true
)]
struct Cli {
    #[command(flatten)]
    day: answer::DayArgs,
    #[command(subcommand)]
    cmd: Option<Top>,
}

#[derive(Subcommand)]
enum Top {
    #[command(flatten)]
    Capture(capture::Cmd),
    #[command(flatten)]
    Answer(answer::Cmd),
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Some(Top::Capture(c)) => capture::run(c),
        Some(Top::Answer(c)) => answer::run(c),
        None => answer::day(cli.day),
    }
}
