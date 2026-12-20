use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand, ValueEnum};
use jiff::{Timestamp, Unit};
use nips::model::{ProviderKind, Ranges};
use nips::snapshot::{self, Status};
use nips::upstream::fetch_ranges;

#[derive(Parser)]
#[command(version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Fetch a provider's ranges and print the first of each family
    Test { provider: ProviderKind },
    /// Fetch and compare with the stored snapshots; writes nothing.
    /// Exit code: 0 all up to date, 1 something differs, 2 an error occurred.
    Check(Selection),
    /// Like `check`, then write the snapshots that are new or changed.
    /// Unchanged snapshots are not touched. Exit code: 0 ok, 2 an error occurred.
    Generate(Selection),
}

#[derive(Args)]
struct Selection {
    /// Providers to process
    #[arg(value_enum, default_values_t = ProviderKind::value_variants().to_vec())]
    providers: Vec<ProviderKind>,
    /// Directory holding the `<provider>.json` snapshots
    #[arg(long, default_value = "data")]
    data_dir: PathBuf,
    /// Accept that groups disappear. Consumers that reference a removed group
    /// by name will fail to evaluate, so this is refused by default.
    #[arg(long)]
    allow_group_removal: bool,
    /// Accept that a provider's prefix count halves or grows more than
    /// fivefold. Refused by default: it usually means a truncated or broken
    /// upstream, which would silently shrink or bloat every consumer's sets.
    #[arg(long)]
    allow_large_change: bool,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let client = match reqwest::Client::builder()
        .user_agent(concat!("nips/", env!("CARGO_PKG_VERSION")))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };

    match cli.command {
        Commands::Test { provider } => match fetch_ranges(provider.upstream(), &client).await {
            Ok(groups) => {
                for (name, g) in &groups {
                    let name = if name.is_empty() { "(ungrouped)" } else { name };
                    let r = &g.ranges;
                    println!(
                        "{provider:?} {name}: {} v4, {} v6 (first: {:?}, {:?}) tags {:?} {:?}",
                        r.v4.len(),
                        r.v6.len(),
                        r.v4.first(),
                        r.v6.first(),
                        g.tags,
                        g.names
                    );
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(2)
            }
        },
        Commands::Check(sel) => run(&client, &sel, false).await,
        Commands::Generate(sel) => run(&client, &sel, true).await,
    }
}

/// Process every selected provider; one failing never stops the others.
async fn run(client: &reqwest::Client, sel: &Selection, write: bool) -> ExitCode {
    // Whole seconds keep the stored timestamp readable.
    let now = Timestamp::now()
        .round(Unit::Second)
        .expect("rounding to seconds cannot overflow");
    let mut failed = false;
    let mut differs = false;

    for &kind in &sel.providers {
        match process(client, sel, kind, now, write).await {
            Ok(Status::Unchanged) => {}
            Ok(_) => differs = true,
            Err(e) => {
                eprintln!("{kind:?}: error: {e}");
                failed = true;
            }
        }
    }

    if failed {
        ExitCode::from(2)
    } else if differs && !write {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

async fn process(
    client: &reqwest::Client,
    sel: &Selection,
    kind: ProviderKind,
    now: Timestamp,
    write: bool,
) -> Result<Status, Box<dyn std::error::Error>> {
    let dir = sel.data_dir.as_path();
    let fetched = fetch_ranges(kind.upstream(), client).await?;
    let new = snapshot::build(kind, fetched, now)?;
    let stored = snapshot::load(dir, kind)?;
    let status = snapshot::compare(stored.as_ref(), &new);

    match &status {
        Status::Unchanged => println!("{kind:?}: up to date"),
        Status::New => println!(
            "{kind:?}: new ({} v4, {} v6)",
            new.ranges.v4.len(),
            new.ranges.v6.len()
        ),
        Status::Changed { added, removed } => {
            println!("{kind:?}: changed");
            print_diff('+', added);
            print_diff('-', removed);
            if let Some(old) = &stored {
                for g in new.groups.keys().filter(|g| !old.groups.contains_key(*g)) {
                    println!("  + group {g}");
                }
            }
        }
    }

    let gone = snapshot::removed_groups(stored.as_ref(), &new);
    for g in &gone {
        println!("  - group {g}");
    }
    let volatile = kind.upstream().volatile_groups();
    if !gone.is_empty() && volatile {
        eprintln!(
            "{kind:?}: warning: groups removed ({}); this provider's groups follow its data",
            gone.join(", ")
        );
    }
    if !gone.is_empty() && !volatile && !sel.allow_group_removal {
        return Err(format!(
            "groups would be removed ({}); consumers referencing them will break. \
             Rerun with --allow-group-removal to accept",
            gone.join(", ")
        )
        .into());
    }
    if let Some((old, now)) = snapshot::size_jump(stored.as_ref(), &new)
        && !sel.allow_large_change
    {
        return Err(format!(
            "prefix count would go from {old} to {now}; upstream may be truncated or broken. \
             Rerun with --allow-large-change to accept"
        )
        .into());
    }

    if write && status != Status::Unchanged {
        let path = snapshot::write(dir, &new)?;
        println!("{kind:?}: wrote {}", path.display());
    }
    Ok(status)
}

/// Above this many prefixes a diff is summarized as counts.
const DIFF_LIMIT: usize = 100;

fn print_diff(sign: char, r: &Ranges) {
    if r.v4.len() + r.v6.len() > DIFF_LIMIT {
        println!("  {sign} {} v4, {} v6 prefixes", r.v4.len(), r.v6.len());
        return;
    }
    for net in &r.v4 {
        println!("  {sign} {net}");
    }
    for net in &r.v6 {
        println!("  {sign} {net}");
    }
}
