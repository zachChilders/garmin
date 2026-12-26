use clap::Parser;

/// Inspect and build Garmin GCD update files.
#[derive(Parser)]
#[command(name = "gcd", version, about)]
struct Cli {}

fn main() {
    let _cli = Cli::parse();
}
